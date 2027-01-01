//! Que carta a câmera está vendo, pelo texto que o leitor tirou dela.
//!
//! A carta só entra sem perguntar quando dois quadros dão a mesma prova limpa, e nenhum a
//! desmente: `proof`. O nome que pode ser um pedaço de outro tem a sua em `parts`, e a carta que
//! não traz o código, até julho de 2014, em `codeless`. Imagem nunca chega aqui.

mod codeless;
mod foil;
mod footer;
mod names;
mod parts;
mod proof;
mod proxy;
mod spoken;
#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

pub use codeless::is_clock_behind;
pub use footer::{Field, FooterReading, Sign, read_footers};
pub use names::{NameBook, NameMatch};
pub use proxy::{
    MODERN_FOOTER, ModernFooter, ProxyClue, ProxyMark, ProxySign, marks_from, marks_text,
};

use self::proof::FRAMES;
use crate::csv::CardFinish;
use crate::storage::StoreError;
use crate::text::name_key;

/// Uma carta, pelo número dela no índice aberto. Outro arquivo tem outros números.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CardNo(pub u32);

/// Uma linha lida.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TextLine {
    pub text: String,
    /// Esquerda, topo, direita e base, em fração da carta.
    pub area: [f32; 4],
    /// A do leitor. Só vai para o registro: ainda não se sabe o que ela vale.
    pub confidence: Option<f32>,
}

/// O que se leu num quadro.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameText {
    pub seq: u64,
    /// Da captura, em milissegundos, por um relógio que não anda para trás.
    pub at_ms: u64,
    /// As linhas da faixa do nome.
    pub name: Vec<TextLine>,
    /// As de cada recorte do rodapé.
    pub footers: Vec<Vec<TextLine>>,
    /// Não se sabe se o quadro é desta carta. O rodapé e o nome exato dele só têm veto: trocam por
    /// pergunta o que entraria sem ele, e mais nada.
    pub only_denies: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScanMode {
    /// Só que carta é. Ela entra sem edição. Nenhuma tela o usa, e ele tem um limite conhecido: o
    /// nome cortado e com uma letra errada pode ser o exato de outra carta.
    Name,
    /// A carta e a edição.
    Printing,
}

/// O que a pessoa escolheu. Não tem valor padrão: quem chama diz tudo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub mode: ScanMode,
    /// A edição travada, pelo código impresso, em minúsculas. As impressões de outra não contam.
    pub set: Option<String>,
    /// O acabamento de toda a pilha. Só escolhe entre duas impressões iguais em tudo o mais.
    pub finish: Option<CardFinish>,
    /// Quanto esperar por uma leitura melhor antes de perguntar.
    pub patience_ms: u64,
}

/// Quando se pergunta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Moment<'a> {
    /// Do mesmo relógio de [`FrameText::at_ms`].
    pub ms: u64,
    /// O dia, `AAAA-MM-DD`. Diz se o índice está velho.
    pub today: &'a str,
}

/// Uma sugestão para [`Limits::patience_ms`]. Não foi medida.
pub const PATIENCE_MS: u64 = 2_000;

/// De que tiragem é a impressão. As duas últimas repetem o rodapé da comum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintKind {
    Regular,
    Promo,
    /// A The List e parecidas.
    Reprint,
}

/// Os idiomas do índice de impressões, na ordem dos bits do arquivo: idioma novo vai no fim. Do
/// hebraico em diante são poucas promos, e os três últimos são klingon, quenya e a língua dos
/// anões.
pub const LANGS: [&str; 20] = [
    "en", "pt", "es", "fr", "de", "it", "ja", "ko", "ru", "zhs", "zht", "ph", "he", "la", "grc",
    "ar", "sa", "tlh", "qya", "dw",
];

/// Um idioma em que a impressão existe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintLang {
    pub lang: String,
    /// O id no Scryfall. O índice só o tem em inglês e em português.
    pub id: Option<String>,
    /// Em que acabamentos ela saiu neste idioma. Vazio se o Scryfall não diz.
    pub finishes: Vec<CardFinish>,
}

/// De quando é o desenho da moldura.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintFrame {
    Y1993,
    Y1997,
    Y2003,
    Y2015,
    Future,
    /// Uma que este programa não conhece. A tela não diz nada dela.
    #[default]
    Other,
}

impl PrintFrame {
    /// Pelo código do arquivo e o nome do Scryfall. Em ordem: o de `Other` é o zero.
    const ALL: [(Self, &str); 5] = [
        (Self::Y1993, "1993"),
        (Self::Y1997, "1997"),
        (Self::Y2003, "2003"),
        (Self::Y2015, "2015"),
        (Self::Future, "future"),
    ];

    /// `Other` no nome que não se conhece.
    pub fn from_name(name: &str) -> Self {
        named(&Self::ALL, name)
    }

    pub fn code(self) -> u32 {
        code(&Self::ALL, self)
    }

    pub fn from_code(code: u32) -> Self {
        coded(&Self::ALL, code)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum PrintBorder {
    Black,
    White,
    Borderless,
    Silver,
    Gold,
    Yellow,
    /// Uma que este programa não conhece. A tela não diz nada dela.
    #[default]
    Other,
}

impl PrintBorder {
    const ALL: [(Self, &str); 6] = [
        (Self::Black, "black"),
        (Self::White, "white"),
        (Self::Borderless, "borderless"),
        (Self::Silver, "silver"),
        (Self::Gold, "gold"),
        (Self::Yellow, "yellow"),
    ];

    /// `Other` no nome que não se conhece.
    pub fn from_name(name: &str) -> Self {
        named(&Self::ALL, name)
    }

    pub fn code(self) -> u32 {
        code(&Self::ALL, self)
    }

    pub fn from_code(code: u32) -> Self {
        coded(&Self::ALL, code)
    }
}

fn named<T: Copy + Default>(all: &[(T, &str)], name: &str) -> T {
    let found = all.iter().find(|(_, known)| *known == name);
    found.map_or_default(|(one, _)| *one)
}

fn code<T: Copy + PartialEq>(all: &[(T, &str)], one: T) -> u32 {
    let mut codes = (1..).zip(all);
    let found = codes.find(|(_, (known, _))| *known == one);
    found.map_or(0, |(code, _)| code)
}

fn coded<T: Copy + Default>(all: &[(T, &str)], code: u32) -> T {
    let mut codes = (1..).zip(all);
    let found = codes.find(|(known, _)| *known == code);
    found.map_or_default(|(_, (one, _))| *one)
}

/// O que se vê numa impressão, para a tela dizer qual é qual. Nenhuma regra a usa.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintLook {
    pub frame: PrintFrame,
    pub border: PrintBorder,
    pub is_full_art: bool,
    pub is_showcase: bool,
    /// A arte vai até as bordas dos lados.
    pub is_extended: bool,
    /// O tipo de promo, com o nome do Scryfall: "prerelease". O que a tela não conhece é só
    /// "Promocional".
    pub promo: Option<String>,
}

/// Uma impressão do índice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Print {
    pub card: CardNo,
    pub oracle_id: String,
    /// O nome em inglês.
    pub name: String,
    /// Edição e número no Scryfall.
    pub set: String,
    pub number: String,
    pub set_name: String,
    /// `AAAA-MM-DD`.
    pub released_at: String,
    pub kind: PrintKind,
    /// O que está escrito no rodapé: o código, em minúsculas, e o número, sem zeros à esquerda.
    /// Na promo e na The List não são os do Scryfall.
    pub printed_set: String,
    pub printed_number: String,
    /// O total que vem depois da barra, "269" em "001/269", se o índice o sabe.
    pub printed_total: Option<u32>,
    /// Há ficha com o mesmo nome, código e número. Sempre pergunta.
    pub has_token: bool,
    /// Há ficha com o nome da carta, em qualquer edição e com qualquer número.
    pub has_named_token: bool,
    /// Os nomes que só algumas impressões da carta trazem: "The Recycler" é a Loxodon Warhammer
    /// de uma Secret Lair. Vazio na que só traz o nome comum.
    pub titles: Vec<String>,
    /// A portuguesa traz o mesmo nome que a inglesa, como a "Valor" da Judgment. Só na antiga, que não
    /// diz o idioma no rodapé. Falso também se o índice é de antes deste campo.
    #[serde(default)]
    pub has_english_pt: bool,
    pub langs: Vec<PrintLang>,
    /// Em que acabamentos ela saiu, em algum idioma. Os de cada um estão em [`PrintLang`].
    pub finishes: Vec<CardFinish>,
    pub look: PrintLook,
    pub modern_footer: ModernFooter,
}

impl Print {
    fn key(&self) -> (&str, &str) {
        (&self.set, &self.number)
    }

    /// A impressão que esta carta é neste acabamento e neste idioma: ela mesma, ou a outra da
    /// mesma edição que traz o mesmo rodapé e só sai assim, como a 283★ da 283. `None` se o índice
    /// não tem nenhuma, ou tem mais de uma. `all` são as impressões da carta.
    pub fn in_finish<'a>(
        &'a self,
        finish: CardFinish,
        lang: &str,
        all: &'a [Self],
    ) -> Option<&'a Self> {
        let has = |print: &Self| {
            let mut langs = print.langs.iter();
            langs.any(|own| own.lang == lang && own.finishes.contains(&finish))
        };
        if has(self) {
            return Some(self);
        }
        let is_twin = |other: &&Self| {
            other.key() != self.key()
                && other.card == self.card
                && other.set == self.set
                && other.kind == self.kind
                && printed(other) == printed(self)
                && has(other)
        };
        let mut twins = all.iter().filter(is_twin);
        twins.next().filter(|_| twins.next().is_none())
    }
}

/// Uma carta, sem dizer a edição.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanCard {
    pub card: CardNo,
    pub oracle_id: String,
    /// O nome em inglês.
    pub name: String,
    /// Uma impressão dela, para a tela mostrar a imagem. Não é a que está na câmera.
    pub picture: Option<String>,
}

/// O índice de impressões, no aparelho.
pub trait ScanIndex {
    fn names(&self) -> &NameBook;
    /// Se há edição com este código impresso.
    fn has_set(&self, printed_set: &str) -> bool;
    /// Todas as impressões que mostram este rodapé, de qualquer tiragem e idioma.
    fn at(&self, printed_set: &str, printed_number: &str) -> Result<Vec<Print>, StoreError>;
    /// Todas as impressões da carta.
    fn printings(&self, card: CardNo) -> Result<Vec<Print>, StoreError>;
    /// As impressões destes pares de edição e número do Scryfall, na mesma ordem. `None` na que o
    /// índice não tem.
    fn prints(&self, pairs: &[(String, String)]) -> Result<Vec<Option<Print>>, StoreError>;
    /// De quando são os dados, começando por `AAAA-MM-DD`.
    fn updated_at(&self) -> &str;
}

/// O que fazer com a carta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Outcome {
    /// Entra sem perguntar.
    Enter(Box<Print>),
    /// Entra sem edição. Só no modo do nome.
    EnterCard(ScanCard),
    /// A pessoa escolhe a impressão. A mais provável vem primeiro, e [`Decision::is_first_likely`]
    /// diz se alguma outra empata com ela.
    AskPrint { prints: Vec<Print>, has_more: bool },
    /// Só falta dizer se é foil: as duas trazem o mesmo rodapé, e o índice as separa pelo
    /// acabamento. A comum vem primeiro.
    AskFinish { prints: Box<[Print; 2]> },
    /// A impressão é certa, e só falta saber se a carta é proxy: o rodapé tem o que uma original
    /// dela não teria. A marca está em [`Decision::proxies`].
    AskProxy(Box<Print>),
    /// A pessoa escolhe a carta. Só no modo do nome.
    AskCard {
        cards: Vec<ScanCard>,
        has_more: bool,
    },
    /// Não se sabe nada dela.
    NoAnswer,
}

/// Por que a resposta é essa. É para o registro e para a tela escolher a frase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Why {
    /// Entrou: o rodapé é de uma impressão só, da carta do nome.
    FooterAndName,
    /// Entrou: o rodapé é de uma impressão só, da carta que a arte sugere. Hoje nenhuma entra assim:
    /// falta o nome.
    FooterAndArt,
    /// Entrou: o número e o total são de uma impressão só da carta, que não traz o código.
    NumberAndName,
    /// Entrou: a carta só tem uma impressão, e nada do rodapé diz que é outra.
    OnlyPrinting,
    /// O mesmo número é o da comum e o da foil.
    TwinFinishes,
    /// Entrou sem edição, com o nome exato.
    ExactName,
    /// Entrou sem edição: o nome está a uma letra desta carta e de nenhuma outra.
    NearName,
    /// O rodapé está certo e serve a mais de uma impressão da carta.
    TwinPrintings,
    /// Faltam dois quadros limpos que leiam juntos este rodapé e o mesmo nome, um que esta
    /// impressão traz. No modo do nome, dois com o nome exato.
    NeedsAnotherFrame,
    /// Um sinal trocado ou perdido levaria a outra impressão da mesma carta. O erro se repete de
    /// um quadro para o outro: mais quadros não o desfazem.
    NearPrinting,
    /// O rodapé serve, e é de outra edição que não a travada.
    AgainstLimits,
    /// Dois quadros leram rodapés diferentes, e os dois servem.
    FramesDisagree,
    /// O mesmo, num quadro só.
    FootersDisagree,
    /// Só se leu rodapé de ficha ("001/025 T"), ou há ficha igual a esta impressão no rodapé. No
    /// modo do nome, também: há ficha com o nome da carta, e nenhum rodapé de carta se leu.
    TokenFooter,
    /// O total depois da barra não é o da edição: pode ser ficha, ou um número mal lido.
    TotalDiffers,
    /// O rodapé é de promo, que não traz o código da edição.
    PromoFooter,
    /// O rodapé existe, e o nome é o de outra carta. Também quando outro quadro leu o da carta.
    FooterOfAnotherCard,
    /// O rodapé existe, e o nome não se leu ou não é de carta nenhuma.
    NameNotRead,
    /// Leu-se um rodapé que o índice não tem, ou que não tem naquele idioma. Em dois quadros,
    /// também quando outros leram um que tem.
    FooterNotInIndex,
    /// O rodapé só fecha trocando algum sinal, ou faltou um pedaço dele.
    ApproximateFooter,
    /// Só se leu o nome.
    NoFooter,
    /// O nome é de mais de uma carta, ou se leram nomes de cartas diferentes.
    SeveralCards,
    /// Há mais de uma carta de nome parecido com o lido, ou a única está longe dele.
    NearNames,
    /// Há texto, e nada nele é de carta.
    UnknownText,
    NothingRead,
}

/// O idioma lido no rodapé ou, sem ele, o do nome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadLang {
    pub lang: String,
    /// O índice tem nesse idioma a impressão que entrou.
    pub is_known: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "cada um é uma pergunta à parte"
)]
pub struct Decision {
    pub outcome: Outcome,
    pub why: Why,
    /// Enquanto é falso, outro quadro ainda pode melhorar a resposta, e a tela não pergunta.
    pub is_final: bool,
    /// Entrou só porque a pessoa travou a edição.
    pub by_choice: bool,
    /// No [`Outcome::AskPrint`], o que se leu aponta a primeira da lista mais do que qualquer outra.
    /// Se é falso, ela só vem primeiro por ser a comum ou a mais nova, e a tela não a destaca.
    pub is_first_likely: bool,
    pub lang: Option<ReadLang>,
    /// Os idiomas que a carta pode ter, quando não se sabe qual: `lang` vem vazio, e a tela pergunta,
    /// só com os que a impressão tem. Quem sabe o idioma não vem aqui, e um só nunca vem.
    pub maybe_langs: Vec<String>,
    /// O nome alternativo que se leu por inteiro, como está em [`Print::titles`]: "Golbez, Clad in
    /// Darkness". Só para a tela: não escolhe carta nem edição. `None` se algum quadro trouxe outro
    /// nome da carta.
    pub title: Option<String>,
    /// Leu-se a estrela. A pessoa confirma.
    pub maybe_foil: bool,
    /// A carta tem o único acabamento brilhante desta impressão, que pode ser o etched. Vale mais que
    /// `maybe_foil`, e só vem no [`Outcome::Enter`]. Falso não diz que a carta é comum.
    pub is_foil: bool,
    /// O rodapé pode ser de ficha. A tela põe "é uma ficha" entre as respostas, porque o índice
    /// só tem cartas.
    pub maybe_token: bool,
    /// Quantas letras o nome lido tem de diferente. `None` sem nome.
    pub name_distance: Option<u8>,
    /// A carta, assim que o nome lido só serve a uma, ainda que falte a edição. É provisória: outro
    /// quadro pode mudá-la, e nenhuma regra a usa. `None` se o nome serve a mais de uma.
    pub card: Option<ScanCard>,
    /// Entre as impressões da resposta, as que têm sinal de proxy. Vazio quase sempre. No
    /// [`Outcome::Enter`] a marca é certa, e a tela a põe à vista. No [`Outcome::AskPrint`] ela é
    /// sempre dúvida.
    pub proxies: Vec<ProxyMark>,
}

impl Decision {
    /// A edição não está provada: nenhum sinal de proxy pode ser certo, porque quem diz que a carta
    /// é antiga é a edição.
    pub fn doubt_proxies(&mut self) {
        for mark in &mut self.proxies {
            mark.sign = ProxySign::Doubt;
        }
    }
}

/// Texto de até tantas letras, no lugar do nome, é sujeira.
const SHORT: usize = 3;
/// Quantas opções a pessoa vê.
const MOST: usize = 8;
/// O lugar do rodapé lido na lista, contado do zero, quando o nome é de outra carta.
const PINNED: usize = 2;

/// O que os quadros lidos da carta que está na câmera dizem, somados. Carta nova, leitura nova.
#[derive(Debug, Clone, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "cada um é uma coisa que se leu"
)]
pub struct CardReading {
    /// A hora do primeiro quadro em que se leu algo.
    start: Option<u64>,
    /// A do primeiro que não é dos que só desmentem.
    own_start: Option<u64>,
    /// As cartas de cada nome lido por inteiro.
    exact: BTreeSet<BTreeSet<CardNo>>,
    near: BTreeMap<CardNo, u8>,
    /// As de nome curto a uma letra do lido, que só o rodapé confirma.
    short: BTreeSet<CardNo>,
    /// As vizinhas da carta parecida com o lido. Só contam no modo do nome.
    beside: BTreeSet<CardNo>,
    /// As de nome parecido com uma linha que não é nome exato de nenhuma.
    approximate: BTreeSet<CardNo>,
    /// Em cada quadro, os nomes lidos por inteiro, pela [`name_key`].
    exact_in: BTreeMap<u64, BTreeSet<String>>,
    /// Em cada quadro, as cartas do nome lido e os nomes que serviram.
    names: BTreeMap<u64, BTreeMap<CardNo, BTreeSet<String>>>,
    /// Os textos em que cada carta foi achada e os nomes que serviram, pela [`name_key`].
    texts: BTreeMap<CardNo, BTreeSet<String>>,
    /// As cartas de cujo nome cada um desses pode ser um pedaço, e quantas letras o nome tem.
    wholes: BTreeMap<String, BTreeMap<CardNo, usize>>,
    /// Um texto deixou de ser guardado: a leitura já tinha textos demais.
    has_lost_text: bool,
    /// Os rodapés lidos sem trocar sinal, e em que quadros. O de ficha não conta.
    literal: BTreeMap<(String, String), BTreeSet<u64>>,
    /// Cada leitura diferente de rodapé, e o quadro de cada recorte que a deu.
    footers: Vec<(FooterReading, Vec<u64>)>,
    /// Leu-se um código com o idioma, conhecido ou não.
    has_code_line: bool,
    /// Num recorte, o código com o idioma era um que o índice não tem.
    has_strange_code: bool,
    /// Esses códigos, com o número do mesmo recorte, e em que quadros.
    strange: BTreeMap<(String, String), BTreeSet<u64>>,
    /// Os quadros que trazem o nome exato de uma carta e, noutra linha, um parecido com o de outras.
    crowded: BTreeMap<u64, BTreeSet<CardNo>>,
    /// Os quadros que só desmentem. Ficam à parte de tudo o mais, e só [`Self::decide`] os lê.
    doubts: Vec<Doubt>,
    /// Os textos do nome que não se parecem com nome nenhum, pela [`name_key`], e em que quadros.
    unknown_names: BTreeMap<String, BTreeSet<u64>>,
    /// Um recorte tinha linha de código e, noutra linha, só o T: pode ser ficha.
    has_lone_token: bool,
    /// Os números de [`footer::loose_numbers`] que não entraram em rodapé nenhum do recorte. Não
    /// provam a impressão, mas desmentem outra.
    loose: Vec<(FooterReading, Vec<u64>)>,
    /// Os totais lidos depois de uma barra, e em que quadros. Põem a lista em ordem, e o que não é o da impressão tira a
    /// certeza da proxy.
    totals: BTreeMap<u32, BTreeSet<u64>>,
    /// Os códigos sozinhos numa linha, e em que quadros. Só põem a lista em ordem.
    lone_codes: BTreeMap<String, BTreeSet<u64>>,
    /// Os anos da linha legal, e em que quadros. Só põem a lista em ordem.
    years: BTreeMap<u32, BTreeSet<u64>>,
    /// Um rodapé trouxe texto que só promo tem ("Game Day"). Põe as promos na frente, e mais nada.
    has_event: bool,
}

/// O que serve de um quadro que só desmente.
#[derive(Debug, Clone)]
struct Doubt {
    seq: u64,
    /// As cartas de cada nome lido por inteiro.
    exact: Vec<BTreeSet<CardNo>>,
    footers: Vec<Vec<TextLine>>,
}

/// O código e o número, se os dois se leram sem trocar sinal.
fn literal(footer: &FooterReading) -> Option<(&String, &String)> {
    footer
        .set
        .literal
        .as_ref()
        .zip(footer.number.literal.as_ref())
}

fn printed(print: &Print) -> (&String, &String) {
    (&print.printed_set, &print.printed_number)
}

fn is_token(footer: &FooterReading) -> bool {
    footer.rarity == Some('T')
}

/// O rodapé traz, com o código, um idioma em que esta impressão não saiu?
fn is_foreign(footer: &FooterReading, print: &Print) -> bool {
    let has = |lang: &str| print.langs.iter().any(|own| own.lang == lang);
    let is_known = footer.set.literal.is_some() && !print.langs.is_empty();
    is_known && footer.lang.is_some_and(|lang| !has(lang))
}

impl CardReading {
    /// Junta um quadro. Compara cada linha do nome com todos os do índice, por isso não se
    /// refaz a cada resposta.
    pub fn push(&mut self, frame: &FrameText, index: &dyn ScanIndex) {
        let mut lines = frame.name.iter().chain(frame.footers.iter().flatten());
        if lines.any(|line| !line.text.trim().is_empty()) {
            self.start.get_or_insert(frame.at_ms);
            if !frame.only_denies {
                self.own_start.get_or_insert(frame.at_ms);
            }
        }
        if frame.only_denies {
            let exact = frame.name.iter();
            let exact = exact.map(|line| {
                let names = index.names();
                names.find(names.without_cost(&line.text)).exact
            });
            self.doubts.push(Doubt {
                seq: frame.seq,
                exact: exact.filter(|cards| !cards.is_empty()).collect(),
                footers: frame.footers.clone(),
            });
            return;
        }
        let (mut exact, mut near) = (BTreeSet::<CardNo>::new(), BTreeSet::new());
        for line in &frame.name {
            let read = index.names().without_cost(&line.text);
            let found = index.names().find(read);
            if found.exact.is_empty() {
                near.extend(found.near.keys().chain(&found.short).copied());
            }
            exact.extend(&found.exact);
            let text = name_key(read);
            let is_like_any = !found.exact.is_empty()
                || !found.near.is_empty()
                || !found.short.is_empty()
                || !found.keys.is_empty();
            if !is_like_any && text.chars().count() > SHORT {
                let frames = self.unknown_names.entry(text.clone()).or_default();
                frames.insert(frame.seq);
            }
            if found.exact.is_empty() {
                self.approximate.extend(found.near.keys());
            } else {
                self.exact.insert(found.exact);
                let read = self.exact_in.entry(frame.seq).or_default();
                read.insert(text.clone());
            }
            self.short.extend(found.short);
            self.beside.extend(found.beside);
            for (card, keys) in found.keys {
                for key in keys.iter().chain([&text]) {
                    self.keep_text(card, key, index.names());
                }
                let names = self.names.entry(frame.seq).or_default();
                names.entry(card).or_default().extend(keys);
            }
            for (card, changed) in found.near {
                let least = self.near.entry(card).or_insert(changed);
                *least = changed.min(*least);
            }
        }
        near.retain(|card| !exact.contains(card));
        if !exact.is_empty() && !near.is_empty() {
            self.crowded.insert(frame.seq, near);
        }
        for crop in &frame.footers {
            self.push_footer(crop, frame.seq, index);
        }
    }

    fn push_footer(&mut self, crop: &[TextLine], seq: u64, index: &dyn ScanIndex) {
        let mut lines: Vec<_> = crop.iter().collect();
        lines.sort_by(|one, other| one.area[1].total_cmp(&other.area[1]));
        let lines: Vec<_> = lines.iter().map(|line| &*line.text).collect();
        let text = lines.join("\n");
        for total in footer::totals(&text) {
            self.totals.entry(total).or_default().insert(seq);
        }
        self.has_event |= lines.iter().any(|line| footer::is_event(line));
        for code in lines.iter().filter_map(|line| footer::lone_code(line)) {
            self.lone_codes.entry(code).or_default().insert(seq);
        }
        for year in lines.iter().filter_map(|line| footer::year(line)) {
            self.years.entry(year).or_default().insert(seq);
        }
        let footers = read_footers(&text, &|set| index.has_set(set));
        let loose = footer::loose_numbers(&text);
        if let Some(code) = footer::code_line(&text) {
            self.has_code_line = true;
            self.has_lone_token |= lines.iter().any(|line| line.trim() == "T");
            if footers.iter().all(|footer| footer.set.is_empty()) {
                self.has_strange_code = true;
                let read = footers.iter().chain(&loose);
                let read = read.filter(|footer| !is_token(footer));
                for number in read.filter_map(|footer| footer.number.literal.clone()) {
                    let frames = self.strange.entry((code.clone(), number)).or_default();
                    frames.insert(seq);
                }
            }
        }
        for loose in loose {
            let is_it = |footer: &FooterReading| footer.number.literal == loose.number.literal;
            if !footers.iter().any(is_it) {
                self.loose.push((loose, vec![seq]));
            }
        }
        for footer in footers {
            if let (Some((set, number)), false) = (literal(&footer), is_token(&footer)) {
                let read = self.literal.entry((set.clone(), number.clone()));
                read.or_default().insert(seq);
            }
            match self.footers.iter_mut().find(|(old, _)| *old == footer) {
                Some((_, crops)) => crops.push(seq),
                None => self.footers.push((footer, vec![seq])),
            }
        }
    }

    /// Os quadros em que algum recorte leu isto.
    fn frames(&self, is_it: impl Fn(&FooterReading) -> bool) -> BTreeSet<u64> {
        let its = self.footers.iter().filter(|(footer, _)| is_it(footer));
        its.flat_map(|(_, crops)| crops).copied().collect()
    }

    fn has_token(&self) -> bool {
        self.footers.iter().any(|(footer, _)| is_token(footer))
    }

    /// Leu-se rodapé de ficha, e nenhum quadro sem ele leu um de carta?
    fn is_only_token(&self) -> bool {
        let tokens = self.frames(is_token);
        let mut read = self.literal.values().flatten();
        !tokens.is_empty() && read.all(|seq| tokens.contains(seq))
    }

    /// Há ficha com o nome, o código e o número de uma destas? Ou só com o nome, e algum quadro leu
    /// rodapé de ficha: o número dela pode sair igual ao da carta, com um sinal trocado.
    fn has_token_twin<'a>(&self, prints: impl IntoIterator<Item = &'a Print>) -> bool {
        let has_token = self.has_token() || self.has_lone_token;
        let mut prints = prints.into_iter();
        prints.any(|print| print.has_token || (has_token && print.has_named_token))
    }

    /// Dois quadros leram o mesmo número com o mesmo código, que o índice não tem? Com o ponto antes
    /// do idioma ele está entre os rodapés.
    fn has_strange_twice(&self) -> bool {
        self.strange.iter().any(|(place, frames)| {
            let dotted = self.literal.get(place).into_iter().flatten();
            frames.iter().chain(dotted).collect::<BTreeSet<_>>().len() >= FRAMES
        })
    }

    /// Dois quadros trazem o mesmo nome, que não se parece com nenhum do índice, e o mesmo rodapé
    /// inteiro, num idioma em que o índice não tem o nome desta carta? Outro quadro não o
    /// reconheceria. O nome que não se leu continua à espera de um que se leia.
    fn is_named_in_unknown(&self, prints: &[Print]) -> bool {
        if self.literal.len() != 1 || !self.loose.is_empty() || !self.cards().is_empty() {
            return false;
        }
        let has_no_name = |lang: &str| {
            let is_there = |print: &Print| print.langs.iter().any(|own| own.lang == lang);
            !matches!(lang, "en" | "pt") || !prints.iter().any(is_there)
        };
        let mut footers = self.footers.iter().filter(|(footer, _)| {
            literal(footer).is_some() && !is_token(footer) && footer.lang.is_some_and(has_no_name)
        });
        footers.any(|(_, crops)| {
            let crops: BTreeSet<_> = crops.iter().collect();
            let mut names = self.unknown_names.values();
            names.any(|frames| crops.iter().filter(|seq| frames.contains(seq)).count() >= FRAMES)
        })
    }

    /// As outras cartas cujo nome veio parecido, em dois quadros, ao lado do exato: a do rodapé lido,
    /// ou a impressão mais nova de cada uma.
    fn rivals(&self, index: &dyn ScanIndex, limits: &Limits) -> Result<Vec<Print>, StoreError> {
        let mut times: BTreeMap<CardNo, usize> = BTreeMap::new();
        for card in self.crowded.values().flatten() {
            *times.entry(*card).or_default() += 1;
        }
        times.retain(|_, times| *times >= FRAMES);
        let cards: Vec<_> = times.into_keys().take(MOST / 2).collect();
        let mut found = self.with_footer(&cards, index)?;
        for card in cards {
            let mut prints = index.printings(card)?;
            prints.sort_by_cached_key(|print| (fits(print, limits), print.released_at.clone()));
            found.extend(prints.pop());
        }
        Ok(found)
    }

    /// As impressões dos rodapés de ficha lidos por inteiro.
    fn token_prints(&self, index: &dyn ScanIndex) -> Result<Vec<Print>, StoreError> {
        let mut all = Vec::new();
        for (footer, _) in self.footers.iter().filter(|(footer, _)| is_token(footer)) {
            if let Some((set, number)) = literal(footer) {
                all.extend(index.at(set, number)?);
            }
        }
        Ok(all)
    }

    /// Leu-se um total que não é o desta impressão, e não dois quadros com o certo?
    fn denies_total(&self, print: &Print) -> bool {
        print.printed_total.is_some_and(|printed| {
            let wrong = self.frames(|footer| footer.total.is_some_and(|total| total != printed));
            let right = self.frames(|footer| footer.total == Some(printed));
            !wrong.is_empty() && right.difference(&wrong).count() < 2
        })
    }

    /// Os quadros que leram, sem trocar sinal, outro código ou outro número.
    fn denials(&self, print: &Print) -> BTreeSet<u64> {
        let is_other = |field: &Field, printed: &String| {
            let literal = field.literal.as_ref();
            literal.is_some_and(|literal| literal != printed)
        };
        self.frames(|footer| {
            !is_token(footer)
                && (is_other(&footer.set, &print.printed_set)
                    || is_other(&footer.number, &print.printed_number))
        })
    }

    /// As outras impressões da carta de que algum recorte é exatamente, e os quadros dele. Quantos
    /// quadros leram esta não importa: na pilha, a outra pode ser a que está na câmera.
    fn read_others(&self, print: &Print, all: &[Print]) -> (Vec<Print>, BTreeSet<u64>) {
        let is_same = |field: &Field, printed: &String| {
            let literal = field.literal.as_ref();
            literal.is_none_or(|literal| literal == printed)
        };
        let is_place = |footer: &FooterReading, print: &Print| {
            is_same(&footer.set, &print.printed_set)
                && is_same(&footer.number, &print.printed_number)
        };
        let has_total = |footer: &FooterReading, print: &Print| {
            let totals = footer.total.zip(print.printed_total);
            totals.is_none_or(|(read, printed)| read == printed)
        };
        let (mut others, mut seqs) = (Vec::<Print>::new(), BTreeSet::new());
        for (footer, frames) in self.footers.iter().chain(&self.loose) {
            let is_exact = footer.set.literal.is_some() || footer.number.literal.is_some();
            let is_its = is_place(footer, print) && has_total(footer, print);
            if !is_exact || footer.is_promo || is_token(footer) || is_its {
                continue;
            }
            // Se só o total difere, ele pode ser o desta sem um pedaço: "220/27".
            // Com outro número, o pedaço de total serve: "166/22" é o 166/229.
            let is_other_number = !is_same(&footer.number, &print.printed_number);
            let is_it = |other: &&Print| {
                let is_total = if is_place(footer, print) {
                    other.printed_total == footer.total
                } else {
                    has_total(footer, other) || (is_other_number && has_part(footer, other))
                };
                is_place(footer, other) && is_total
            };
            let found = all.iter().filter(is_it);
            let before = others.len();
            others.extend(found.cloned());
            if others.len() > before {
                seqs.extend(frames);
            }
        }
        (others, seqs)
    }

    /// Os nomes lidos que esta impressão traz, e em que quadros cada um. `all` são as da mesma
    /// carta: o nome que só algumas trazem não serve às outras, nem o nome em português à que não
    /// saiu em português.
    fn names_of(
        &self,
        print: &Print,
        all: &[Print],
        names: &NameBook,
        is_exact: bool,
    ) -> BTreeMap<&String, BTreeSet<u64>> {
        let has = |print: &Print, key: &String| {
            let mut titles = print.titles.iter();
            titles.any(|title| name_key(title) == *key)
        };
        let is_spoken = |key: &String| {
            let lang = names.lang(print.card, key).unwrap_or("en");
            lang == "en" || print.langs.iter().any(|own| own.lang == lang)
        };
        let is_its = |key: &String| {
            has(print, key) || (is_spoken(key) && !all.iter().any(|other| has(other, key)))
        };
        let mut found: BTreeMap<_, BTreeSet<u64>> = BTreeMap::new();
        for (seq, cards) in &self.names {
            let exact = self.exact_in.get(seq);
            let is_read = |key: &String| exact.is_some_and(|read| read.contains(key));
            for key in cards.get(&print.card).into_iter().flatten() {
                if (!is_exact || is_read(key)) && is_its(key) {
                    found.entry(key).or_default().insert(*seq);
                }
            }
        }
        found
    }

    /// Os quadros em que se leu um nome que esta impressão traz.
    fn named_frames(&self, print: &Print, all: &[Print], names: &NameBook) -> BTreeSet<u64> {
        let names = self.names_of(print, all, names, false);
        names.into_values().flatten().collect()
    }

    /// Em que ordem ficam as impressões que o rodapé lido não separa: a comum, a promo e a The List.
    /// Com texto de promo à vista, a promo passa à frente.
    fn rank(&self, print: &Print) -> u8 {
        match print.kind {
            PrintKind::Promo if self.has_event || self.has_promo() => 0,
            PrintKind::Regular => 1,
            PrintKind::Promo => 2,
            PrintKind::Reprint => 3,
        }
    }

    /// As que o rodapé não separa: primeiro as da pista lida, pela [`Self::clue`], e depois na ordem de
    /// [`Self::rank`], da mais nova à mais velha. O texto de promo vale mais que as pistas.
    fn by_clue_and_kind(&self, prints: Vec<Print>) -> Vec<Print> {
        let years: BTreeMap<_, _> = prints
            .iter()
            .filter(|print| print.kind == PrintKind::Regular)
            .map(|print| (printed(print), year_of(print)))
            .collect();
        let clue = |print: &Print| {
            // A The List traz impresso o ano da original.
            let original = years.get(&printed(print)).copied();
            let original = original.filter(|_| print.kind == PrintKind::Reprint);
            self.clue(print, original.unwrap_or_else(|| year_of(print)))
        };
        let clues: Vec<_> = prints.iter().map(clue).collect();
        let mut all: Vec<_> = clues.into_iter().zip(prints).collect();
        all.sort_by(|(_, one), (_, other)| other.released_at.cmp(&one.released_at));
        all.sort_by_key(|(clue, print)| {
            let rank = self.rank(print);
            (rank > 0, *clue, rank)
        });
        all.into_iter().map(|(_, print)| print).collect()
    }

    /// O que se leu sozinho numa linha e é desta impressão: o código, o número e o ano. O menor vem
    /// primeiro. `year` é o ano que ela traz impresso.
    fn clue(&self, print: &Print, year: Option<u32>) -> (bool, bool, Reverse<usize>) {
        let code = self.lone_codes.get(&print.printed_set);
        let has_number = self.loose.iter().any(|(footer, frames)| {
            footer.number.literal.as_ref() == Some(&print.printed_number)
                && self.times_named(frames, print.card) > 0
        });
        let years = year.and_then(|year| self.years.get(&year));
        (
            self.times_named(code.into_iter().flatten(), print.card) == 0,
            !has_number,
            Reverse(
                self.times_named(years.into_iter().flatten(), print.card)
                    .min(FRAMES),
            ),
        )
    }

    /// Em quantos destes quadros se leu também o nome da carta. Os outros podem ser de outra.
    fn times_named<'a>(&self, frames: impl IntoIterator<Item = &'a u64>, card: CardNo) -> usize {
        let is_named = |seq: &&'a u64| {
            let cards = self.names.get(*seq);
            cards.is_some_and(|cards| cards.contains_key(&card))
        };
        frames.into_iter().filter(is_named).count()
    }

    /// O de [`Decision::is_first_likely`], com as impressões de cada rodapé lido. Sem nenhuma, vale se
    /// o resto do que se leu aponta uma só. Com um rodapé, se o texto de promo escolhe uma dele.
    fn is_first_likely(
        &self,
        why: Why,
        read: &[(Vec<Print>, &BTreeSet<u64>)],
        is_pointed: bool,
    ) -> bool {
        match (why, read) {
            (Why::PromoFooter | Why::ApproximateFooter | Why::NoFooter, []) => is_pointed,
            (Why::TwinPrintings | Why::PromoFooter, [(prints, _)]) => {
                let promos = prints.iter().filter(|print| self.rank(print) == 0);
                promos.count() == 1
            }
            _ => false,
        }
    }

    /// Um quadro trouxe, junto do nome que esta impressão tem, um pedaço do rodapé dela, ou texto de
    /// promo? O rodapé sem o nome pode ser o de outra carta que passou.
    fn is_backed(&self, print: &Print, all: &[Print], names: &NameBook) -> bool {
        let is_in = |field: &Field, own: &String| {
            let mut read = field.literal.iter().chain(&field.guesses);
            read.any(|read| read == own)
        };
        // O código sem um sinal, ou grudado no idioma, é palpite: sozinho, não apoia nenhuma.
        let mut frames = self.frames(|footer| {
            footer.set.literal.as_ref() == Some(&print.printed_set)
                || is_in(&footer.number, &print.printed_number)
                || footer.is_promo && print.kind == PrintKind::Promo
        });
        let total = print.printed_total;
        let total = total.and_then(|total| self.totals.get(&total));
        frames.extend(total.into_iter().flatten());
        let with_name = self.named_frames(print, all, names);
        let is_event = self.has_event && print.kind == PrintKind::Promo;
        !self.denies_total(print)
            && !self.points_elsewhere(print, all)
            && !with_name.is_empty()
            && (is_event || !frames.is_disjoint(&with_name))
    }

    /// Algum quadro leu, sem trocar sinal, um número, um código ou um total que é de outra impressão da
    /// carta e não desta? Aí podem ser duas, e nenhuma é o palpite. Também se o número é o total de
    /// outra, ou um algarismo só e sem mais nada: os dois são o que sobra de um rodapé cortado.
    fn points_elsewhere(&self, print: &Print, all: &[Print]) -> bool {
        let is_other = |is_its: &dyn Fn(&Print) -> bool| !is_its(print) && all.iter().any(is_its);
        let has_total = |print: &Print, read: &str| {
            let total = print.printed_total.map(|total| total.to_string());
            total.as_deref() == Some(read)
        };
        let is_apart = |footer: &FooterReading| {
            let set = footer.set.literal.as_ref();
            let is_bare = footer.set.is_empty() && footer.total.is_none();
            footer.number.literal.as_ref().is_some_and(|read| {
                let is_cut = read.len() == 1 || all.iter().any(|print| has_total(print, read));
                (is_bare && is_cut) || is_other(&|print| print.printed_number == *read)
            }) || set.is_some_and(|read| is_other(&|print| print.printed_set == *read))
        };
        let mut read = self.footers.iter().chain(&self.loose);
        let mut totals = self.totals.keys();
        read.any(|(footer, _)| is_apart(footer))
            || totals.any(|read| is_other(&|print| print.printed_total == Some(*read)))
    }

    /// As de um código e número, na ordem de [`Self::rank`].
    fn ranked_at(
        &self,
        index: &dyn ScanIndex,
        set: &str,
        number: &str,
    ) -> Result<Vec<Print>, StoreError> {
        let mut prints = index.at(set, number)?;
        prints.sort_by_key(|print| self.rank(print));
        Ok(prints)
    }

    fn has_promo(&self) -> bool {
        self.footers.iter().any(|(footer, _)| footer.is_promo)
    }

    /// O nome lido pode ser o desta carta? O exato de outra carta diz que não, seja o que for
    /// que a arte diga.
    fn agrees(&self, card: CardNo, art: &[Print]) -> bool {
        if self.exact.is_empty() {
            let is_near = self.near.contains_key(&card) || self.short.contains(&card);
            is_near || art.iter().any(|print| print.card == card)
        } else {
            self.exact.iter().all(|cards| cards.contains(&card))
        }
    }

    fn distance(&self, card: CardNo) -> Option<u8> {
        if self.exact.iter().any(|cards| cards.contains(&card)) {
            Some(0)
        } else {
            let short = self.short.contains(&card).then_some(1);
            self.near.get(&card).copied().or(short)
        }
    }

    /// As cartas do nome lido, da mais parecida à menos.
    fn cards(&self) -> Vec<CardNo> {
        let exact: BTreeSet<_> = self.exact.iter().flatten().copied().collect();
        let mut near: Vec<_> = self.near.iter().map(|(card, far)| (*far, *card)).collect();
        near.sort_unstable();
        let near = near.into_iter().map(|(_, card)| card);
        let near = near.filter(|card| !exact.contains(card));
        exact.iter().copied().chain(near).collect()
    }

    /// As cartas que o nome diz sem dúvida entre exato e parecido.
    fn named(&self) -> Vec<CardNo> {
        let mut cards = self.cards();
        if !self.exact.is_empty() {
            cards.retain(|card| self.distance(*card) == Some(0));
        }
        cards
    }

    /// As de [`Self::named`], e as parecidas com outra linha.
    fn read_cards(&self) -> Vec<CardNo> {
        let mut cards = self.named();
        let more = self.approximate.iter().filter(|card| !cards.contains(card));
        let more: Vec<_> = more.copied().collect();
        cards.extend(more);
        cards
    }

    /// O código e o número que podem ser o rodapé: primeiro os do mesmo recorte, e depois os de
    /// recortes diferentes do mesmo quadro.
    fn guesses(&self) -> Vec<(&String, &String)> {
        fn read(field: &Field) -> impl Iterator<Item = &String> {
            field.literal.iter().chain(&field.guesses)
        }
        let mut all = Vec::new();
        for is_apart in [false, true] {
            for (at, (one, frames)) in self.footers.iter().enumerate() {
                for (place, (other, others)) in self.footers.iter().enumerate() {
                    let is_together = frames.iter().any(|seq| others.contains(seq));
                    if (at != place) != is_apart || !is_together {
                        continue;
                    }
                    for set in read(&one.set) {
                        all.extend(read(&other.number).map(|number| (set, number)));
                    }
                }
            }
        }
        all
    }
}

/// A lista curta, sem repetir.
struct List<'a> {
    limits: &'a Limits,
    /// As que fazem perguntar. Ficam na lista, digam os limites o que disserem.
    read: Vec<Print>,
    /// As do rodapé lido, quando o nome é de outra carta: ficam entre as três primeiras.
    pinned: Vec<Print>,
    prints: Vec<Print>,
}

impl List<'_> {
    fn add(&mut self, prints: impl IntoIterator<Item = Print>) {
        for print in prints {
            let is_new = self.prints.iter().all(|old| old.key() != print.key());
            if is_new {
                self.prints.push(print);
            }
        }
    }

    /// A edição travada tira opções, mas nunca todas: se a lista ficaria vazia, a pessoa vê tudo.
    /// O rodapé de outra edição vale mais que ela, e também mostra tudo.
    fn finish(mut self, why: Why) -> Outcome {
        let limits = self.limits;
        let read = std::mem::take(&mut self.read);
        let is_read = |print: &Print| read.iter().any(|read| read.key() == print.key());
        let keep = |print: &Print| fits(print, limits) || is_read(print);
        if why != Why::AgainstLimits && self.prints.iter().any(keep) {
            self.prints.retain(keep);
        }
        if self.prints.is_empty() {
            return Outcome::NoAnswer;
        }
        for (at, pinned) in (PINNED..).zip(&self.pinned) {
            let found = self
                .prints
                .iter()
                .position(|print| print.key() == pinned.key());
            if let Some(found) = found.filter(|found| *found > at) {
                let print = self.prints.remove(found);
                self.prints.insert(at, print);
            }
        }
        let has_more = self.prints.len() > MOST;
        self.prints.truncate(MOST);
        Outcome::AskPrint {
            prints: self.prints,
            has_more,
        }
    }
}

impl List<'_> {
    /// A pergunta com esta lista. A primeira só é a mais provável se a edição travada não a tirou.
    fn ask(self, why: Why, is_first_likely: bool, is_final: bool) -> Answer {
        let first = self.prints.first().cloned();
        let outcome = self.finish(why);
        let is_kept = matches!(&outcome, Outcome::AskPrint { prints, .. }
            if prints.first() == first.as_ref());
        Answer {
            is_first_likely: is_first_likely && is_kept,
            ..Answer::new(outcome, why, is_final)
        }
    }
}

fn fits(print: &Print, limits: &Limits) -> bool {
    let mut locked = limits.set.iter();
    locked.all(|set| *set == print.printed_set)
}

/// O total lido é o começo ou o fim do desta impressão? O "00" é o que sobrou de "008".
fn has_part(footer: &FooterReading, print: &Print) -> bool {
    let totals = footer.total.zip(print.printed_total);
    totals.is_some_and(|(read, printed)| {
        let (read, printed) = (read.to_string(), printed.to_string());
        read == "0" || printed.starts_with(&read) || printed.ends_with(&read)
    })
}

/// Um sinal trocado ou perdido leva de um texto ao outro?
fn is_near(one: &str, other: &str) -> bool {
    let is_changed = |a: &str, b: &str| {
        let is_same_length = a.chars().count() == b.chars().count();
        is_same_length && a.chars().zip(b.chars()).filter(|(a, b)| a != b).count() == 1
    };
    // Sem um dos sinais. No número, os zeros da frente não contam: "0329" sem o 2 é o 39.
    let is_cut = |whole: &str, read: &str| {
        (0..whole.chars().count()).any(|lost| {
            let signs = whole.chars().enumerate().filter(|(at, _)| *at != lost);
            let left: String = signs.map(|(_, sign)| sign).collect();
            left.trim_start_matches('0') == read.trim_start_matches('0')
        })
    };
    is_changed(one, other) || is_cut(one, other) || is_cut(other, one)
}

/// O ano em que a impressão saiu, se o índice o diz.
fn year_of(print: &Print) -> Option<u32> {
    print.released_at.get(..4)?.parse().ok()
}

fn is_near_number(one: &Print, other: &Print) -> bool {
    let padded = |print: &Print| format!("{:0>4}", print.printed_number);
    let (one, other) = (padded(one), padded(other));
    one != other && is_near(&one, &other)
}

/// Um sinal trocado ou perdido levaria de uma à outra?
fn is_one_sign_away(one: &Print, other: &Print) -> bool {
    if one.printed_set == other.printed_set {
        is_near_number(one, other)
    } else {
        one.printed_number == other.printed_number && is_near(&one.printed_set, &other.printed_set)
    }
}

/// Dois algarismos trocados, perdidos ou a mais levariam de uma à outra, na mesma edição?
fn is_two_signs_away(one: &Print, other: &Print) -> bool {
    let digits = |print: &Print| print.printed_number.chars().collect::<Vec<_>>();
    one.printed_set == other.printed_set
        && one.printed_number != other.printed_number
        && names::distance(&digits(one), &digits(other), 2).is_some()
}

impl CardReading {
    /// Decide pelo que já se leu. Quem chama pergunta de novo quando o prazo passa, ainda que não
    /// chegue quadro novo. `art` são as impressões que a arte sugere, da mais parecida à menos; hoje
    /// vem vazia.
    ///
    /// Os quadros que só desmentem não estão na leitura que responde. Se ela deixa entrar, a resposta
    /// se refaz com eles, e só vale se for a mesma.
    pub fn decide(
        &self,
        now: Moment<'_>,
        index: &dyn ScanIndex,
        limits: &Limits,
        art: &[Print],
    ) -> Result<Decision, StoreError> {
        let mut answer = self.answer(now.today, index, limits, art)?;
        let whole = (!self.doubts.is_empty()).then(|| self.with_doubts(index));
        let whole = whole.as_ref();
        if let Some(whole) = whole.filter(|_| answer.is_settled()) {
            let whole = whole.answer(now.today, index, limits, art)?;
            answer = answer.against(whole, self, index, limits)?;
        }
        // O quadro que só desmente não encurta a espera de quem entra.
        let since = if answer.is_ask() {
            self.start
        } else {
            self.own_start
        };
        let waited = since.map(|since| now.ms.saturating_sub(since));
        let is_late = waited.is_some_and(|waited| waited >= limits.patience_ms);
        let entered = match &answer.outcome {
            Outcome::Enter(print) => Some(print),
            _ => None,
        };
        let card = match &answer.outcome {
            Outcome::Enter(print) => Some(print.card),
            Outcome::EnterCard(card) => Some(card.card),
            _ => self.cards().first().copied(),
        };
        let known = match &answer.outcome {
            Outcome::AskFinish { prints } => Some(prints[0].card),
            Outcome::Enter(_) | Outcome::EnterCard(_) => card,
            _ => match self.read_cards()[..] {
                [only] => Some(only),
                _ => None,
            },
        };
        let known = known.map(|card| scan_card(index, card)).transpose()?;
        // Com a impressão decidida, só contam as leituras dela.
        let is_its = |footer: &FooterReading| {
            entered.is_none_or(|print| {
                footer.set.literal.as_ref() == Some(&print.printed_set)
                    && footer.number.literal.as_ref() == Some(&print.printed_number)
            })
        };
        let mut langs = BTreeMap::new();
        let (mut stars, mut total) = (0, 0);
        for (footer, crops) in self.footers.iter().filter(|(footer, _)| is_its(footer)) {
            total += crops.len();
            stars += if footer.sign == Some(Sign::Star) {
                crops.len()
            } else {
                0
            };
            if let Some(lang) = footer.lang {
                *langs.entry(lang).or_insert(0) += crops.len();
            }
        }
        let title = known.as_ref().map(|card| self.title_of(card, index));
        let title = title.transpose()?.flatten();
        let named = known.as_ref().map(|card| (card.card, title.is_some()));
        let (lang, maybe_langs) = self.lang_of(&answer.outcome, named, langs, index)?;
        let decision = Decision {
            is_final: answer.is_final || is_late,
            by_choice: answer.by_choice,
            is_first_likely: answer.is_first_likely,
            why: answer.why,
            lang,
            maybe_langs,
            title,
            maybe_foil: stars * 2 > total,
            is_foil: false,
            maybe_token: answer.is_ask()
                && (self.has_token() || matches!(answer.why, Why::TokenFooter | Why::TotalDiffers)),
            name_distance: card.and_then(|card| self.distance(card)),
            card: known,
            outcome: answer.outcome,
            proxies: Vec::new(),
        };
        let whole = whole.unwrap_or(self);
        let mut decision = self.look_for_proxy(whole, decision, index, limits, now)?;
        decision.is_foil = self.is_foil(whole, &decision, index, limits)?;
        Ok(decision)
    }

    /// O idioma da carta da resposta, ou os que ela pode ter. `named` é a carta, e se o nome lido foi
    /// um alternativo, que não diz o idioma: a portuguesa também traz "Godzilla, King of the Monsters".
    fn lang_of(
        &self,
        outcome: &Outcome,
        named: Option<(CardNo, bool)>,
        mut footers: BTreeMap<&'static str, usize>,
        index: &dyn ScanIndex,
    ) -> Result<(Option<ReadLang>, Vec<String>), StoreError> {
        let all;
        let prints = match outcome {
            Outcome::Enter(print) => std::slice::from_ref(&**print),
            Outcome::AskPrint { prints, .. } => &prints[..],
            Outcome::AskFinish { prints } => &prints[..],
            Outcome::EnterCard(card) => {
                all = index.printings(card.card)?;
                &all[..]
            }
            _ => &[],
        };
        // Na pergunta, a impressão certa pode estar fora da lista.
        let is_all = !prints.is_empty() && !matches!(outcome, Outcome::AskPrint { .. });
        // O rodapé dela que saiu sem o número também diz o idioma.
        if let (true, Outcome::Enter(print)) = (footers.is_empty(), outcome) {
            let is_its = |footer: &FooterReading| {
                footer.set.literal.as_ref() == Some(&print.printed_set)
                    && footer.number.literal.is_none()
            };
            let its = self.footers.iter().filter(|(footer, _)| is_its(footer));
            for (lang, crops) in its.filter_map(|(footer, crops)| Some((footer.lang?, crops))) {
                *footers.entry(lang).or_insert(0) += crops.len();
            }
        }
        // Com mais do que cabe na lista, a certa pode ser uma das que ficaram fora.
        let is_shared = match (outcome, named) {
            (Outcome::AskPrint { has_more: true, .. }, Some((card, _))) => {
                let all = index.printings(card)?;
                all.iter().any(|print| print.has_english_pt)
            }
            _ => prints.iter().any(|print| print.has_english_pt),
        };
        let prints = (prints, is_all, is_shared);
        let (mut lang, maybe) = self.spoken(named, prints, &footers, index.names());
        if let (Some(lang), false) = (&mut lang, matches!(outcome, Outcome::Enter(_))) {
            lang.is_known = false;
        }
        Ok((lang, maybe))
    }

    /// Põe na resposta os sinais de proxy. Nenhuma prova de nome ou de edição muda: a dúvida troca
    /// a entrada por pergunta, e a certeza só acompanha a impressão provada.
    fn look_for_proxy(
        &self,
        whole: &Self,
        mut decision: Decision,
        index: &dyn ScanIndex,
        limits: &Limits,
        now: Moment<'_>,
    ) -> Result<Decision, StoreError> {
        let prints = match &decision.outcome {
            Outcome::Enter(print) => std::slice::from_ref(&**print),
            Outcome::AskPrint { prints, .. } => &prints[..],
            Outcome::AskFinish { prints } => &prints[..],
            _ => &[],
        };
        let mut is_waiting = false;
        for print in prints {
            if let Some(found) = self.proxy_sign(whole, print, index)? {
                is_waiting |= found.is_waiting;
                decision.proxies.push(found.mark);
            }
        }
        let is_doubt = |mark: &ProxyMark| mark.sign == ProxySign::Doubt;
        decision.outcome = match decision.outcome {
            Outcome::Enter(print) if decision.proxies.iter().any(is_doubt) => {
                let waited = self.start.map(|start| now.ms.saturating_sub(start));
                let is_late = waited.is_some_and(|waited| waited >= limits.patience_ms);
                decision.is_final = !is_waiting || is_late;
                Outcome::AskProxy(print)
            }
            outcome => outcome,
        };
        if matches!(decision.outcome, Outcome::AskPrint { .. }) {
            decision.doubt_proxies();
        }
        Ok(decision)
    }

    fn answer(
        &self,
        today: &str,
        index: &dyn ScanIndex,
        limits: &Limits,
        art: &[Print],
    ) -> Result<Answer, StoreError> {
        match limits.mode {
            ScanMode::Name => by_name(self, index),
            ScanMode::Printing => {
                let answer = by_footer(self, index, limits, art, today)?;
                parts::check(answer, self, index, limits)
            }
        }
    }

    /// Esta leitura, com os rodapés e os nomes exatos dos quadros que só desmentem.
    fn with_doubts(&self, index: &dyn ScanIndex) -> Self {
        let mut all = self.clone();
        for doubt in &self.doubts {
            all.exact.extend(doubt.exact.iter().cloned());
            for crop in &doubt.footers {
                all.push_footer(crop, doubt.seq, index);
            }
        }
        all
    }
}

struct Answer {
    outcome: Outcome,
    why: Why,
    /// Outro quadro não mudaria nada.
    is_final: bool,
    by_choice: bool,
    /// O de [`Decision::is_first_likely`].
    is_first_likely: bool,
}

impl Answer {
    fn new(outcome: Outcome, why: Why, is_final: bool) -> Self {
        Self {
            outcome,
            why,
            is_final,
            by_choice: false,
            is_first_likely: false,
        }
    }

    fn is_ask(&self) -> bool {
        !matches!(self.outcome, Outcome::Enter(_) | Outcome::EnterCard(_))
    }

    /// Dá a carta ou a edição como certa? A pergunta do acabamento também dá.
    fn is_settled(&self) -> bool {
        !self.is_ask() || matches!(self.outcome, Outcome::AskFinish { .. })
    }

    /// Esta resposta, se a que conta também os quadros que só desmentem é a mesma. Senão, pergunta.
    fn against(
        self,
        whole: Self,
        reading: &CardReading,
        index: &dyn ScanIndex,
        limits: &Limits,
    ) -> Result<Self, StoreError> {
        if self.outcome == whole.outcome {
            return Ok(self);
        }
        if !whole.is_settled() && whole.outcome != Outcome::NoAnswer {
            return Ok(whole);
        }
        let mut cards = Vec::new();
        let mut prints = Vec::new();
        for outcome in [self.outcome, whole.outcome] {
            match outcome {
                Outcome::Enter(print) => prints.push(*print),
                Outcome::AskFinish { prints: both } => prints.extend(*both),
                Outcome::EnterCard(card) => cards.push(card),
                _ => {}
            }
        }
        let why = Why::FramesDisagree;
        let Some(first) = prints.first() else {
            let has_more = false;
            return Ok(Self::new(Outcome::AskCard { cards, has_more }, why, true));
        };
        let all = index.printings(first.card)?;
        Ok(codeless::ask(reading, limits, why, first, &prints, &all))
    }

    fn nothing(reading: &CardReading) -> Self {
        let why = if reading.start.is_some() {
            Why::UnknownText
        } else {
            Why::NothingRead
        };
        Self::new(Outcome::NoAnswer, why, false)
    }
}

/// O que o rodapé diz contra a carta entrar só pelo nome, e se outro quadro não o desfaz.
fn token_doubt(
    reading: &CardReading,
    index: &dyn ScanIndex,
    card: CardNo,
) -> Result<Option<(Why, bool)>, StoreError> {
    let mut good = Vec::new();
    for (set, number) in reading.literal.keys() {
        good.extend(index.at(set, number)?);
    }
    good.retain(|print| print.card == card);
    let mut tokens = reading.token_prints(index)?;
    tokens.retain(|print| print.card == card);
    let has_twin = reading.has_token_twin(good.iter().chain(&tokens));
    let has_namesake = || -> Result<bool, StoreError> {
        let all = index.printings(card)?;
        Ok(all
            .iter()
            .any(|print| print.has_token || print.has_named_token))
    };
    Ok(if has_twin {
        Some((Why::TokenFooter, true))
    } else if reading.is_only_token()
        || (good.is_empty() && (reading.has_token() || has_namesake()?))
    {
        Some((Why::TokenFooter, false))
    } else if good.iter().any(|print| reading.denies_total(print)) {
        Some((Why::TotalDiffers, false))
    } else {
        None
    })
}

/// As cartas dos rodapés lidos por inteiro que não são de nenhuma destas.
fn cards_of_other_footers(
    reading: &CardReading,
    index: &dyn ScanIndex,
    cards: &[CardNo],
) -> Result<Vec<CardNo>, StoreError> {
    let mut found = BTreeSet::new();
    for (set, number) in reading.literal.keys() {
        let prints = index.at(set, number)?;
        if !prints.iter().any(|print| cards.contains(&print.card)) {
            found.extend(prints.iter().map(|print| print.card));
        }
    }
    Ok(found.into_iter().collect())
}

/// O nome exato com outra carta a uma letra também pergunta: "Alarma" pode ser "Alarmar" com o
/// fim comido pelo reflexo. O parecido, e o que é pedaço do nome de outra carta, só entram se o
/// rodapé prova que é esta.
fn by_name(reading: &CardReading, index: &dyn ScanIndex) -> Result<Answer, StoreError> {
    let is_exact = !reading.exact.is_empty();
    let is_close = |card: CardNo| reading.distance(card).is_some_and(|far| far <= 1);
    let mut cards = reading.cards();
    if is_exact {
        cards.retain(|card| is_close(*card));
        let whole = reading.read_whole(&cards);
        cards.sort_by_key(|card| !whole.contains(card));
    }
    let Some(first) = cards.first().copied() else {
        return Ok(Answer::nothing(reading));
    };
    let others = cards_of_other_footers(reading, index, &cards)?;
    let doubt = token_doubt(reading, index, first)?;
    let is_only = cards.len() == 1 && (is_exact || reading.beside.is_empty());
    // O nome parecido, e o que pode ser um pedaço de outro, só com o rodapé.
    let is_whole = is_exact && reading.wholes(first).is_empty();
    let is_proven = || -> Result<bool, StoreError> {
        Ok(reading.is_settled(first, index)?
            && (is_whole && reading.is_named_twice(first, index)?
                || reading.is_card_proven(first, &reading.wholes(first), index)?))
    };
    if is_only && is_close(first) && doubt.is_none() && is_proven()? {
        let why = if is_exact {
            Why::ExactName
        } else {
            Why::NearName
        };
        let card = scan_card(index, first)?;
        return Ok(Answer::new(Outcome::EnterCard(card), why, true));
    }
    let (wholes, _) = reading.open_wholes(&reading.read_cards(), index)?;
    let suggested = reading.with_footer(&wholes, index)?;
    let has_other = !others.is_empty() || !suggested.is_empty();
    let doubt = doubt.or(has_other.then_some((Why::FooterOfAnotherCard, false)));
    let is_waiting = is_whole || !reading.with_footer(&cards, index)?.is_empty();
    let why = if let Some((why, _)) = doubt {
        why
    } else if is_exact && reading.named().len() > 1 {
        Why::SeveralCards
    } else if is_only && wholes.is_empty() && is_waiting {
        Why::NeedsAnotherFrame
    } else {
        Why::NearNames
    };
    // A do rodapé logo depois da primeira, ou antes, se o nome lido é um pedaço do dela. As vizinhas
    // no fim.
    let mut suggested = suggested.iter().map(|print| print.card);
    let rest = std::mem::take(&mut cards).into_iter().skip(1);
    let beside = reading.beside.iter().filter(|_| !is_exact).copied();
    let all = suggested.next().into_iter().chain([first]).chain(suggested);
    let all = all.chain(others).chain(rest).chain(beside).chain(wholes);
    for card in all {
        if !cards.contains(&card) {
            cards.push(card);
        }
    }
    let has_more = cards.len() > MOST;
    cards.truncate(MOST);
    let cards: Result<_, _> = cards
        .into_iter()
        .map(|card| scan_card(index, card))
        .collect();
    let cards = cards?;
    Ok(Answer::new(
        Outcome::AskCard { cards, has_more },
        why,
        doubt.is_some_and(|(_, is_final)| is_final),
    ))
}

fn scan_card(index: &dyn ScanIndex, card: CardNo) -> Result<ScanCard, StoreError> {
    let prints = index.printings(card)?;
    let id = |print: &Print| print.langs.iter().find_map(|lang| lang.id.clone());
    let picture = prints
        .iter()
        .filter_map(|print| {
            Some((
                print.kind == PrintKind::Regular,
                &print.released_at,
                id(print)?,
            ))
        })
        .max();
    let missing = || StoreError::Failed(format!("índice: a carta {} não tem impressão", card.0));
    let picture = picture.map(|(.., id)| id);
    let first = prints.first().ok_or_else(missing)?;
    Ok(ScanCard {
        card,
        oracle_id: first.oracle_id.clone(),
        name: first.name.clone(),
        picture,
    })
}

fn by_footer(
    reading: &CardReading,
    index: &dyn ScanIndex,
    limits: &Limits,
    art: &[Print],
    today: &str,
) -> Result<Answer, StoreError> {
    if let Some(answer) = codeless::answer(reading, index, limits, today)? {
        return Ok(answer);
    }
    // Os rodapés que são da carta do nome ou da arte, e os que são de outra.
    let (mut its, mut others, mut pinned) = (Vec::new(), Vec::new(), Vec::new());
    // O mesmo rodapé, em dois quadros, que não é de impressão nenhuma da carta: a que está na câmera
    // pode ser uma que o índice não tem.
    let mut is_unknown = reading.has_strange_twice();
    for ((set, number), frames) in &reading.literal {
        let prints = reading.ranked_at(index, set, number)?;
        // A arte diz que carta é, e nunca a edição: as gêmeas dela continuam aqui.
        let agrees = |print: &Print| reading.agrees(print.card, art);
        let (same, other): (Vec<_>, Vec<_>) = prints.into_iter().partition(agrees);
        if !same.is_empty() {
            its.push((same, frames));
        } else if frames.len() >= FRAMES {
            is_unknown = true;
        }
        pinned.extend(most_likely(&other, limits));
        others.extend(other);
    }
    its.sort_by_key(|(_, frames)| Reverse(frames.len()));
    let has_promo = reading.has_promo();
    // O T só trava a carta que tem ficha com o nome dela. Nas outras, é leitura ruim daquele quadro.
    let mut tokens = reading.token_prints(index)?;
    tokens.retain(|print| reading.agrees(print.card, art));
    // Uma de cada rodapé primeiro: as gêmeas de um não escondem o outro.
    let first = |(prints, _): &(Vec<Print>, _)| most_likely(prints, limits);
    let firsts: Vec<_> = its.iter().filter_map(first).collect();
    let read = its.iter().flat_map(|(prints, _)| prints).chain(&tokens);
    let read: Vec<_> = read.cloned().collect();
    let has_twin = reading.has_token_twin(&read);
    let has_token = has_twin || reading.is_only_token();
    let is_denied = |print: &Print| reading.denies_total(print);
    let has_other_total = matches!(&its[..], [(prints, _)] if prints.iter().any(is_denied));
    if let [(prints, frames)] = &its[..]
        && !(has_promo || has_token || has_other_total || is_unknown)
        && let Some(answer) = one_footer(reading, index, limits, prints, frames)?
    {
        return Ok(answer);
    }

    let named = reading.named();
    let why = if has_token {
        Why::TokenFooter
    } else if its.len() > 1 {
        let frames: BTreeSet<_> = its.iter().flat_map(|(_, frames)| *frames).collect();
        if frames.len() > 1 {
            Why::FramesDisagree
        } else {
            Why::FootersDisagree
        }
    } else if has_promo {
        Why::PromoFooter
    } else if let ([(prints, _)], false) = (&its[..], is_unknown) {
        let first = prints.first().map(|print| print.card);
        if prints.iter().any(|print| Some(print.card) != first) {
            Why::SeveralCards
        } else if has_other_total {
            Why::TotalDiffers
        } else if !prints.iter().any(|print| fits(print, limits)) {
            Why::AgainstLimits
        } else {
            Why::TwinPrintings
        }
    } else if !others.is_empty() && !named.is_empty() {
        Why::FooterOfAnotherCard
    } else if !others.is_empty() {
        Why::NameNotRead
    } else if !reading.literal.is_empty() {
        Why::FooterNotInIndex
    } else if reading.footers.iter().any(|(footer, _)| !footer.is_promo) {
        Why::ApproximateFooter
    } else if reading.exact.len() > 1 || (!reading.exact.is_empty() && named.len() > 1) {
        Why::SeveralCards
    } else if named.len() > 1 {
        Why::NearNames
    } else {
        Why::NoFooter
    };
    let is_settled = matches!(why, Why::TwinPrintings | Why::SeveralCards) && its.len() == 1;
    // A ficha igual não se desfaz: outro quadro também pergunta.
    let is_final = is_settled
        || has_twin
        || (is_unknown && !its.is_empty())
        || (why == Why::NameNotRead && reading.is_named_in_unknown(&others));

    let mut list = List {
        limits,
        read: match why {
            Why::TokenFooter | Why::TotalDiffers => read.clone(),
            Why::FramesDisagree | Why::FootersDisagree => firsts.clone(),
            Why::FooterOfAnotherCard | Why::NameNotRead => pinned.clone(),
            _ => Vec::new(),
        },
        pinned: if its.is_empty() { pinned } else { Vec::new() },
        prints: Vec::new(),
    };
    list.add(firsts);
    list.add(read);
    let is_pointed = add_likely(&mut list, reading, index, others, art)?;
    let is_first_likely = reading.is_first_likely(why, &its, is_pointed);
    let answer = list.ask(why, is_first_likely, is_final);
    if answer.outcome == Outcome::NoAnswer && reading.footers.is_empty() {
        return Ok(Answer::nothing(reading));
    }
    Ok(answer)
}

/// A que os limites deixam, ou a primeira.
fn most_likely(prints: &[Print], limits: &Limits) -> Option<Print> {
    let fitting = prints.iter().find(|print| fits(print, limits));
    fitting.or(prints.first()).cloned()
}

/// Os rodapés de duas impressões da carta vieram de quadros diferentes ou de um só?
fn disagreement(some: &BTreeSet<u64>, others: &BTreeSet<u64>) -> Why {
    if some.union(others).count() > 1 {
        Why::FramesDisagree
    } else {
        Why::FootersDisagree
    }
}

/// Um rodapé só serve. `None` se ele é de mais de uma impressão.
fn one_footer(
    reading: &CardReading,
    index: &dyn ScanIndex,
    limits: &Limits,
    prints: &[Print],
    frames: &BTreeSet<u64>,
) -> Result<Option<Answer>, StoreError> {
    let left: Vec<_> = prints.iter().filter(|print| fits(print, limits)).collect();
    let [print] = left[..] else {
        return Ok(None);
    };
    let all = index.printings(print.card)?;
    let named = reading.named_frames(print, &all, index.names());
    let proofs = reading.proofs(print, &all, index.names());
    let is_denied = proofs == 0;
    // O que se repetiu é o número com o total: o código, lido uma vez, não separa a vizinha.
    let is_by_total =
        proofs >= FRAMES && reading.proofs_by_code(print, &all, index.names(), |_| true) < FRAMES;
    // Dos quatro algarismos sozinhos, dois podem estar errados.
    let is_by_alone = proofs >= FRAMES && !is_by_total && {
        let is_whole = |footer: &FooterReading| !proof::is_long_alone(footer);
        reading.proofs_by_code(print, &all, index.names(), is_whole) < FRAMES
    };
    let is_near = |other: &&Print| {
        is_one_sign_away(print, other)
            || (is_by_total && codeless::has_near_total(print, other))
            || (is_by_alone && is_two_signs_away(print, other))
    };
    let near: Vec<_> = all.iter().filter(is_near).cloned().collect();
    let rivals = reading.rivals(index, limits)?;
    let is_foreign = reading.is_foreign_twice(print);
    let (read, seqs) = reading.read_others(print, &all);
    let is_doubtful = is_foreign || !rivals.is_empty();
    if proofs < FRAMES || is_doubtful || !near.is_empty() || !read.is_empty() {
        let why = if !read.is_empty() {
            disagreement(&seqs, frames)
        } else if !rivals.is_empty() {
            Why::SeveralCards
        } else if is_foreign {
            Why::FooterNotInIndex
        } else if is_denied || near.is_empty() {
            Why::NeedsAnotherFrame
        } else {
            Why::NearPrinting
        };
        let mut list = List {
            limits,
            read: read.iter().chain(&near).chain(&rivals).cloned().collect(),
            pinned: Vec::new(),
            prints: Vec::new(),
        };
        list.add([print.clone()]);
        let is_settled = !read.is_empty() || is_doubtful;
        let is_other_kind = reading.has_event && print.kind != PrintKind::Promo;
        let is_sure = why == Why::NeedsAnotherFrame && !reading.points_elsewhere(print, &all);
        let is_first_likely = is_sure && !(is_settled || is_denied || is_other_kind);
        list.add(read);
        list.add(rivals);
        // As que trazem o nome que esta não traz.
        let titled = |other: &&Print| !reading.named_frames(other, &all, index.names()).is_empty();
        list.add(
            all.iter()
                .filter(|_| named.is_empty())
                .filter(titled)
                .cloned(),
        );
        list.add(near);
        list.add(reading.by_clue_and_kind(all));
        let is_final = is_settled || (why == Why::NearPrinting && !is_by_total);
        return Ok(Some(list.ask(why, is_first_likely, is_final)));
    }
    let entered = Outcome::Enter(Box::new(print.clone()));
    Ok(Some(Answer::new(entered, Why::FooterAndName, true)))
}

/// O resto da lista, do mais provável ao menos. Se ela estava vazia, diz se o que se leu aponta uma
/// impressão só acima das outras.
fn add_likely(
    list: &mut List<'_>,
    reading: &CardReading,
    index: &dyn ScanIndex,
    others: Vec<Print>,
    art: &[Print],
) -> Result<bool, StoreError> {
    let was_empty = list.prints.is_empty();
    let named = reading.named();
    let mut own = Vec::new();
    let mut cards = named.clone();
    if cards.is_empty() {
        cards.extend(art.iter().map(|print| print.card));
        cards.sort_unstable();
        cards.dedup();
    }
    for card in cards.iter().take(MOST) {
        own.extend(index.printings(*card)?);
    }
    let all = own.clone();
    let mut own = reading.by_clue_and_kind(own);
    let whole = reading.read_whole(&cards);
    own.sort_by_key(|print| !whole.contains(&print.card));
    // Quantas aponta a primeira pista que serviu a alguma.
    let mut clued = 0;
    let count = |clued: &mut usize, list: &List<'_>| {
        if *clued == 0 {
            *clued = list.prints.len();
        }
    };
    let promos = own.iter().filter(|print| reading.rank(print) == 0);
    list.add(promos.cloned());
    count(&mut clued, list);
    // Da carta, na edição lida: o número é que pode estar errado.
    for (set, number) in reading.literal.keys() {
        let far = |print: &Print| {
            let number: Option<i64> = number.parse().ok();
            let printed: Option<i64> = print.printed_number.parse().ok();
            number.zip(printed).map_or(i64::MAX, |(a, b)| (a - b).abs())
        };
        let mut same: Vec<_> = own
            .iter()
            .filter(|print| print.printed_set == *set)
            .collect();
        same.sort_by_key(|print| far(print));
        list.add(same.into_iter().cloned());
    }
    // O rodapé certo com o nome ilegível: aqui ele é a melhor pista.
    if named.is_empty() {
        list.add(others.iter().cloned());
    }
    // O código e o número juntos, ainda que um deles seja palpite.
    for (set, number) in reading.guesses() {
        let found = reading.ranked_at(index, set, number)?;
        let is_named = |print: &Print| named.is_empty() || named.contains(&print.card);
        list.add(found.into_iter().filter(is_named));
    }
    count(&mut clued, list);
    // Só o número, ou só a edição.
    let is_read = |print: &&Print, footer: &FooterReading| {
        let mut sets = footer.set.literal.iter().chain(&footer.set.guesses);
        let is_set = sets.any(|set| *set == print.printed_set);
        is_set || footer.number.literal.as_ref() == Some(&print.printed_number)
    };
    for (footer, _) in &reading.footers {
        list.add(own.iter().filter(|print| is_read(print, footer)).cloned());
    }
    count(&mut clued, list);
    // O total lido, ainda que sem o número. Vem depois do número e da edição: um terreno tem dezenas
    // de impressões com o mesmo total, e elas não deixariam lugar para a do número lido. E só vale o
    // do quadro que trouxe o nome: o outro pode ser de outra carta.
    let has_total = |print: &&Print| {
        let total = print.printed_total;
        let frames = total.and_then(|total| reading.totals.get(&total));
        reading.times_named(frames.into_iter().flatten(), print.card) > 0
    };
    list.add(own.iter().filter(has_total).cloned());
    count(&mut clued, list);
    list.add(art.iter().cloned());
    list.add(own);
    list.add(others);
    let first = list.prints.first().filter(|_| was_empty && clued == 1);
    let is_backed = |print: &Print| reading.is_backed(print, &all, index.names());
    Ok(named.len() == 1 && first.is_some_and(is_backed))
}
