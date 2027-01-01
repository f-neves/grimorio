//! A leva: as cartas que passaram pela câmera, na ordem, e o que cada uma pôs na coleção. É só
//! deste aparelho, e fechar o aplicativo não a perde.

use serde::{Deserialize, Serialize};

use crate::collection::{CollectionCard, CollectionWritten, LocationId};
use crate::csv::{CardCondition, CardFinish};
use crate::scan::{Decision, Outcome, ProxyMark, ProxySign, marks_from, marks_text};
use crate::storage::Reply;
use crate::tags::TagKey;
use crate::text::normalize_name;

/// Identificador de uma leva, um uuid que a tela cria.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BatchId(pub String);

/// O que vale para as próximas cartas da leva.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchDefaults {
    /// Para onde elas vão. `None` é sem local.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<LocationId>,
    pub condition: CardCondition,
    /// `None` na leva misturada, em que a tela pergunta, e em [`Self::is_finish_auto`].
    pub finish: Option<CardFinish>,
    /// Ninguém escolheu o acabamento: foil se a estrela se provou, pergunta se ela só apareceu, e comum
    /// no resto. Só vale com `finish` vazio. Falso na leva de antes dele.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_finish_auto: bool,
    /// O idioma de quando não deu para ler.
    pub lang: Option<String>,
    pub proxy: bool,
    /// Da leva gravada quando a pessoa podia garantir que não havia promo. Não muda mais nada.
    pub no_promos: bool,
    /// A edição travada, pelo código impresso, em minúsculas.
    pub set: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub id: BatchId,
    /// Em milissegundos desde 1970, como `closed_at`.
    pub opened_at: i64,
    /// Vazia na leva aberta. Só uma está aberta por vez.
    pub closed_at: Option<i64>,
    pub defaults: BatchDefaults,
    /// O local foi excluído. Nenhuma carta nova entra na coleção até a pessoa dizer outro.
    pub is_place_lost: bool,
}

/// A leva com as cartas dela, na ordem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchRead {
    pub batch: Batch,
    pub cards: Vec<BatchCard>,
    /// As cartas com cópias cuja linha não existe mais, pelo `no`, na ordem: as que [`Kept::LineGone`]
    /// recusaria. A linha que se juntou a outra não sumiu.
    #[serde(default)]
    pub gone: Vec<u32>,
}

/// A resposta de [`BatchStore::start`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchStarted {
    pub read: BatchRead,
    /// Já havia outra leva aberta: é ela que vem, e a pedida não foi criada.
    pub is_other: bool,
}

/// Até onde se chegou com a carta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BatchStep {
    /// Falta a pessoa dizer a edição, o acabamento ou se é uma ficha.
    Ask,
    /// É igual à vizinha: falta saber se é outra cópia.
    Twin,
    /// O leitor não soube que carta é.
    Unread,
    /// Era a mesma carta da vizinha.
    Same,
    /// Resolvida. Com zero cópias, a pessoa a tirou, ainda que nunca se tenha sabido que carta era.
    In,
}

impl BatchStep {
    const ALL: [Self; 5] = [Self::Ask, Self::Twin, Self::Unread, Self::Same, Self::In];

    /// Código gravado no banco.
    pub fn code(self) -> &'static str {
        match self {
            Self::Ask => "ask",
            Self::Twin => "twin",
            Self::Unread => "unread",
            Self::Same => "same",
            Self::In => "in",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|step| step.code() == code)
    }
}

/// O que falta a pessoa dizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AskWhat {
    Edition,
    Finish,
    /// Se é uma ficha.
    Token,
    /// Em que idioma ela está. A edição e o acabamento já se sabem.
    Lang,
    /// Se é uma proxy. O resto já se sabe.
    Proxy,
}

/// Em que ponto está a pergunta da carta, para a tela a refazer ao retomar a leva. Muda com as
/// respostas. Têm-na a [`BatchStep::Ask`], a [`BatchStep::Twin`] e a [`BatchStep::Same`], em que
/// guarda como a carta estava, para o caso de "é a mesma" voltar a ser pergunta.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchAsking {
    /// `None` se só falta saber se é outra cópia.
    #[serde(default)]
    pub what: Option<AskWhat>,
    /// O acabamento que a pessoa já disse, quando ainda faltam as cópias.
    #[serde(default)]
    pub finish: Option<CardFinish>,
}

/// A outra leitura da leva que a pessoa disse ser esta carta.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchSame {
    pub no: u32,
    /// O nome da outra quando a pessoa respondeu. Ela pode ter sido corrigida depois.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// A impressão da outra naquela hora: edição e número no Scryfall.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print: Option<(String, String)>,
}

/// O que o leitor disse da carta. Fica gravado como veio, para a conta dos erros dele. Fora
/// `defaults` e os que vêm depois dele, que quem os põe é a tela.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "cada um é uma pergunta à parte"
)]
pub struct BatchReading {
    /// O nome da regra, o de [`crate::scan::Why`]. É texto para que uma regra renomeada não
    /// impeça de ler a leva velha.
    pub why: String,
    pub by_choice: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    /// Os idiomas entre os quais não se soube decidir. A pergunta deles volta com a leva.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub maybe_langs: Vec<String>,
    /// O de [`Decision::is_first_likely`]. Falso na leva de antes dele.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_first_likely: bool,
    pub maybe_foil: bool,
    /// O de [`Decision::is_foil`]. Falso na leva de antes dele.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_foil: bool,
    pub maybe_token: bool,
    /// As impressões da resposta, na ordem: edição e número no Scryfall. São as da pergunta, a
    /// comum e a foil se só falta o acabamento, ou a que entrou. Não mudam quando a pessoa corrige.
    /// A tela as relê do índice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<(String, String)>,
    #[serde(default)]
    pub has_more: bool,
    /// Os sinais de proxy que o leitor deu, pela [`marks_text`]. O que ele só vê depois da resposta
    /// a tela junta com [`Self::add_proxy`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<String>,
    /// A pessoa já mexeu na marca de proxy desta carta, ainda que a tenha deixado como estava. Daí em
    /// diante nenhum sinal do leitor a muda.
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_proxy_chosen: bool,
    /// Os padrões da leva quando a carta passou, com a marca de proxy que a pessoa pôs na pergunta
    /// dela. O local é só anotação: pode já ter sido excluído.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub defaults: Option<BatchDefaults>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asking: Option<BatchAsking>,
    /// As leituras da leva de que a pessoa já disse que esta é outra cópia.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub against: Vec<u32>,
    /// A primeira leitura da leva desde que a câmera ficou vazia.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unbroken_from: Option<u32>,
    /// Só com [`BatchStep::Same`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub same_as: Option<BatchSame>,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "é o que o serde pede")]
fn is_false(value: &bool) -> bool {
    !value
}

impl BatchReading {
    pub fn of(decision: &Decision) -> Self {
        let (prints, has_more) = match &decision.outcome {
            Outcome::Enter(print) | Outcome::AskProxy(print) => {
                (std::slice::from_ref(&**print), false)
            }
            Outcome::AskPrint { prints, has_more } => (&prints[..], *has_more),
            Outcome::AskFinish { prints } => (&prints[..], false),
            Outcome::EnterCard(_) | Outcome::AskCard { .. } | Outcome::NoAnswer => (&[][..], false),
        };
        let options = prints.iter();
        let options = options.map(|print| (print.set.clone(), print.number.clone()));
        Self {
            why: format!("{:?}", decision.why),
            by_choice: decision.by_choice,
            lang: decision.lang.as_ref().map(|read| read.lang.clone()),
            maybe_langs: decision.maybe_langs.clone(),
            is_first_likely: decision.is_first_likely,
            maybe_foil: decision.maybe_foil,
            is_foil: decision.is_foil,
            maybe_token: decision.maybe_token,
            options: options.collect(),
            has_more,
            proxy: marks_text(&decision.proxies),
            is_proxy_chosen: false,
            defaults: None,
            asking: None,
            against: Vec::new(),
            unbroken_from: None,
            same_as: None,
        }
    }

    pub fn proxies(&self) -> Vec<ProxyMark> {
        self.proxy.as_deref().map_or_default(marks_from)
    }

    /// Junta um sinal que veio depois. O que já estava fica, para a conta dos erros do leitor. A estrela
    /// deixa de valer: a cópia impressa traz a da original.
    pub fn add_proxy(&mut self, mark: ProxyMark) {
        let mut marks = self.proxies();
        if !marks.contains(&mark) {
            marks.push(mark);
        }
        self.proxy = marks_text(&marks);
        self.is_foil = false;
    }

    fn has_certain_proxy(&self) -> bool {
        let marks = self.proxies();
        marks.iter().any(|mark| mark.sign == ProxySign::Certain)
    }
}

/// O que fica em [`BatchCard::auto`] depois do pedido. Não muda com a correção da pessoa. Muda com a
/// marca de proxy que o leitor deu depois de a carta entrar: é dele, e não da pessoa.
pub fn auto_after(old: Option<&BatchCard>, ask: &BatchAsk) -> Option<BatchEntry> {
    let Some(old) = old else {
        return ask.entry.clone().filter(|_| ask.is_auto);
    };
    let mut auto = old.auto.clone()?;
    let is_new = ask.reading.has_certain_proxy() && !old.reading.has_certain_proxy();
    // A marca que a pessoa já tinha mudado é dela.
    let before = old.entry.as_ref();
    let is_untouched = before.is_some_and(|entry| entry.proxy == auto.proxy);
    let is_marked = ask.entry.as_ref().is_some_and(|entry| entry.proxy);
    auto.proxy |= is_new && is_untouched && is_marked;
    Some(auto)
}

/// Uma impressão, com o que a coleção precisa. O id é obrigatório: o idioma de que o índice não
/// o tem vira pergunta, e nunca outra impressão calada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchPrint {
    /// O id no Scryfall, no idioma da carta.
    pub id: String,
    pub oracle_id: String,
    pub set: String,
    pub number: String,
}

/// O que se grava da carta na coleção.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchEntry {
    pub name: String,
    /// `None` é a carta sem edição.
    pub print: Option<BatchPrint>,
    pub finish: CardFinish,
    pub condition: CardCondition,
    pub proxy: bool,
    /// Para onde a cópia vai ao entrar. Depois, vale onde a pessoa a deixou.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<LocationId>,
}

/// Como uma carta da leva deve ficar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchAsk {
    /// O lugar dela na leva. Só cresce, e não recomeça quando o leitor reabre.
    pub no: u32,
    /// A [`BatchCard::rev`] que a tela viu. `None` na carta nova.
    pub seen: Option<u32>,
    pub step: BatchStep,
    /// O nome para a lista, se já se sabe.
    pub name: Option<String>,
    pub reading: BatchReading,
    /// Pedida na [`BatchStep::Twin`] e em toda carta com cópias.
    pub entry: Option<BatchEntry>,
    /// Quantas cópias a carta passa a ter na coleção, ao todo. Só com [`BatchStep::In`].
    pub copies: u32,
    /// O leitor decidiu sozinho. Só conta na primeira vez que a carta é gravada.
    pub is_auto: bool,
    /// A pessoa disse sim a [`Kept::LineTouched`] ou a [`Kept::LineGone`], e isto é o que a
    /// pergunta mostrou. Se já não é assim, ela se repete. Vale só para este pedido.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take_anyway: Option<LineSeen>,
    /// A pessoa não escolheu nada na carta desfeita, e `entry` não conta: com cópias, é o "Pôr de
    /// volta", e ela vem como diz a [`BatchCard::was`]. Falso, `entry` é a última escolha dela, ainda
    /// que igual à que a leva já tinha. Só vale na carta que perdeu as cópias.
    #[serde(default)]
    pub as_it_was: bool,
}

/// Como estava a linha da coleção quando a carta perdeu as cópias, com o que a pessoa mudou lá.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineWas {
    pub entry: BatchEntry,
    #[serde(default)]
    pub for_trade: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagKey>,
}

impl LineWas {
    /// `entry` é a que a leva tinha: dela vem o que a linha não diz da impressão.
    pub fn of(line: &CollectionCard, entry: &BatchEntry) -> Self {
        let known = entry.print.as_ref();
        let print = line.printing_id.as_ref().map(|id| {
            if let Some(print) = known.filter(|print| print.id == *id) {
                return print.clone();
            }
            let sheet = line.printing.as_ref();
            BatchPrint {
                id: id.clone(),
                oracle_id: line.oracle_id.clone().unwrap_or_default(),
                set: sheet.map_or_default(|sheet| sheet.set_code.clone()),
                number: sheet.map_or_default(|sheet| sheet.collector_number.clone()),
            }
        });
        Self {
            entry: BatchEntry {
                name: line.name.clone(),
                print,
                finish: line.finish,
                condition: line.condition,
                proxy: line.proxy,
                location: line.location.clone(),
            },
            for_trade: line.for_trade,
            tags: line.tags.clone(),
        }
    }
}

/// A linha como a pergunta a mostrou.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LineSeen {
    /// A de [`Kept::LineTouched`], como veio.
    Here { line: Box<CollectionCard> },
    /// Não havia mais linha: [`Kept::LineGone`].
    Gone,
}

/// Uma carta da leva, como está gravada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchCard {
    pub no: u32,
    /// Quantas vezes ela foi gravada.
    pub rev: u32,
    pub step: BatchStep,
    pub name: Option<String>,
    pub reading: BatchReading,
    pub entry: Option<BatchEntry>,
    /// Quantas cópias ela tem, as do último pedido. Se a pessoa tirou alguma por outro caminho, a
    /// coleção tem menos, e tirá-las pergunta.
    pub copies: u32,
    /// O que o leitor deu sem a pessoa responder. Não muda com a correção: [`auto_after`].
    pub auto: Option<BatchEntry>,
    /// Só na que perdeu as cópias, e enquanto não as tem de volta. A tela mostra a carta por ela, e
    /// é dela que parte o que a pessoa mudar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<LineWas>,
    /// O que a leva dizia, se a carta voltou com o que a pessoa mudou na coleção. É com ela, e não
    /// com `entry`, que a conta dos erros do leitor compara `auto`: [`Self::told`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub told: Option<BatchEntry>,
    /// Quando a pessoa conferiu, em milissegundos desde 1970.
    pub checked_at: Option<i64>,
}

impl BatchCard {
    /// O que se disse da carta na leva: sem o que a pessoa mudou na coleção.
    pub fn told(&self) -> Option<&BatchEntry> {
        self.told.as_ref().or(self.entry.as_ref())
    }

    /// A `entry` que o pedido quer mesmo. A que volta como estava traz a da linha, e a que já voltou
    /// fica com a que tem.
    pub fn wanted(&self, ask: &BatchAsk) -> Option<BatchEntry> {
        let own = if self.copies > 0 || ask.copies == 0 {
            self.entry.as_ref()
        } else {
            self.was.as_ref().map(|was| &was.entry)
        };
        let own = own.filter(|_| ask.as_it_was);
        own.or(ask.entry.as_ref()).cloned()
    }

    /// A carta já está como o pedido diz?
    pub fn is_done(&self, ask: &BatchAsk) -> bool {
        // Na desfeita, a pessoa pode escolher justo o que a leva já tinha, contra o que a linha
        // dizia. O pedido de desfazer que se repete traz a `rev` de antes.
        let is_choice = ask.copies == 0
            && !ask.as_it_was
            && ask.seen == Some(self.rev)
            && self
                .was
                .as_ref()
                .is_some_and(|was| Some(&was.entry) != ask.entry.as_ref());
        !is_choice
            && self.step == ask.step
            && self.name == ask.name
            && self.reading == ask.reading
            && self.entry == ask.entry
            && self.copies == ask.copies
    }

    /// `was` depois deste pedido, que não tirou cópias, e `told`. `entry` é a [`Self::wanted`].
    pub fn after(
        &self,
        ask: &BatchAsk,
        entry: Option<&BatchEntry>,
    ) -> (Option<LineWas>, Option<BatchEntry>) {
        let told = self.told().zip(entry);
        let Some(was) = &self.was else {
            let before = self.entry.as_ref();
            let told = told.zip(before).filter(|_| self.told.is_some());
            let told = told.map(|((told, now), before)| told.changed(before, now));
            return (None, told.filter(|told| Some(told) != entry));
        };
        if ask.copies == 0 && ask.as_it_was {
            return (Some(was.clone()), self.told.clone());
        }
        let told = told.map(|(told, now)| told.changed(&was.entry, now));
        let told = told.filter(|told| Some(told) != entry);
        // A última escolha da pessoa manda. A troca e as etiquetas são da carta de antes.
        let next = entry.filter(|_| ask.copies == 0).map(|entry| {
            let is_same = was.entry.is_same_card(entry);
            LineWas {
                entry: entry.clone(),
                for_trade: is_same && was.for_trade,
                tags: was.tags.iter().filter(|_| is_same).cloned().collect(),
            }
        });
        (next, told)
    }
}

impl BatchEntry {
    /// A mesma impressão? Só o id diz: o resto vem do índice, que pode ter mudado desde a gravação.
    pub fn is_same_print(&self, other: &Self) -> bool {
        let id = |entry: &Self| entry.print.as_ref().map(|print| print.id.clone());
        id(self) == id(other)
    }

    /// A mesma carta, de qualquer edição?
    pub fn is_same_card(&self, other: &Self) -> bool {
        if self.print.is_some() && self.is_same_print(other) {
            return true;
        }
        let card = |entry: &Self| entry.print.as_ref().map(|print| print.oracle_id.clone());
        match (card(self), card(other)) {
            (Some(one), Some(other)) if !one.is_empty() && !other.is_empty() => one == other,
            _ => normalize_name(&self.name) == normalize_name(&other.name),
        }
    }

    /// Esta, com o que mudou de `before` para `after`.
    #[must_use]
    pub fn changed(&self, before: &Self, after: &Self) -> Self {
        fn pick<'a, T: PartialEq>(own: &'a T, before: &T, after: &'a T) -> &'a T {
            if before == after { own } else { after }
        }
        let is_same_print = before.is_same_print(after);
        Self {
            name: pick(&self.name, &before.name, &after.name).clone(),
            print: if is_same_print { self } else { after }.print.clone(),
            finish: *pick(&self.finish, &before.finish, &after.finish),
            condition: *pick(&self.condition, &before.condition, &after.condition),
            proxy: *pick(&self.proxy, &before.proxy, &after.proxy),
            location: pick(&self.location, &before.location, &after.location).clone(),
        }
    }
}

/// A resposta de [`BatchStore::keep`]. Só `Done` gravou.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Kept {
    Done {
        card: Box<BatchCard>,
        /// O que mudou na coleção, sem `undo`. `None` se nada mudou nela.
        written: Option<Box<CollectionWritten>>,
    },
    /// A carta já não é a que a tela viu. Vem como está, ou nada, se não há.
    Outdated { card: Option<Box<BatchCard>> },
    /// É preciso tirar cópias, e a pessoa tirou ou separou cópias desta linha por outro caminho:
    /// a que se tiraria pode não ser a da leva.
    LineTouched { line: Box<CollectionCard> },
    /// A linha em que as cópias entraram não existe mais.
    LineGone,
    /// O local foi excluído. A tela pergunta o destino e chama [`BatchStore::set_defaults`].
    PlaceLost,
    /// A leva está fechada, e não aceita carta nova.
    Closed,
}

/// Interface da leva.
///
/// À parte das da coleção pelo motivo de sempre: a tela leva todos os pedidos da interface que
/// usa.
///
/// A leva que não se lê é [`StoreError::UnreadableBatch`], com o id dela, em `open`, em `start`, em
/// `set_defaults` e em `keep`. Só `close` a aceita.
///
/// [`StoreError::UnreadableBatch`]: crate::storage::StoreError::UnreadableBatch
pub trait BatchStore {
    /// A leva aberta, se há uma.
    fn open(&self) -> Reply<Option<BatchRead>>;
    /// Começa uma leva. Com o id de uma que já existe, devolve-a como está, ainda que fechada. Se a
    /// aberta não se lê, vem o erro com o id dela, e nada se cria nem se fecha.
    fn start(&self, batch: BatchId, defaults: BatchDefaults) -> Reply<BatchStarted>;
    /// Vale das próximas cartas em diante.
    fn set_defaults(&self, batch: BatchId, defaults: BatchDefaults) -> Reply<Batch>;
    /// Deixa a carta como o pedido diz, e a coleção junto. O pedido é o estado, e não a mudança:
    /// repetido, não faz mais nada.
    fn keep(&self, batch: BatchId, card: BatchAsk) -> Reply<Kept>;
    /// Fecha a leva, sem ler as cartas nem os padrões, e diz quando ela fechou, em milissegundos
    /// desde 1970. `is_checked` diz que a pessoa conferiu todas as que entraram sozinhas.
    fn close(&self, batch: BatchId, is_checked: bool) -> Reply<i64>;
}

#[cfg(test)]
mod tests {
    use super::{AskWhat, BatchAsking, BatchDefaults, BatchReading, BatchSame, BatchStep};
    use crate::csv::CardFinish;
    use crate::scan::{
        Decision, Outcome, ProxyClue, ProxyMark, ProxySign, ReadLang, Why, marks_from, marks_text,
    };

    /// O automático se grava, e a leva de antes dele abre sem ele.
    #[test]
    fn the_automatic_finish_is_written_only_when_true() {
        let old = r#"{"condition":"NearMint","finish":null,"lang":null,"proxy":false,"no_promos":false,"set":null}"#;
        let defaults: BatchDefaults = serde_json::from_str(old).unwrap();
        assert!(!defaults.is_finish_auto);
        assert_eq!(serde_json::to_string(&defaults).unwrap(), old);
        let defaults = BatchDefaults {
            is_finish_auto: true,
            ..defaults
        };
        let text = serde_json::to_string(&defaults).unwrap();
        assert_eq!(
            serde_json::from_str::<BatchDefaults>(&text).unwrap(),
            defaults
        );
    }

    #[test]
    fn the_codes_come_back() {
        for step in BatchStep::ALL {
            assert_eq!(BatchStep::from_code(step.code()), Some(step));
        }
        assert_eq!(BatchStep::from_code("outro"), None);
    }

    #[test]
    fn a_reading_keeps_the_rule_and_the_language() {
        let decision = Decision {
            outcome: Outcome::NoAnswer,
            why: Why::NeedsAnotherFrame,
            is_final: true,
            by_choice: true,
            is_first_likely: false,
            lang: Some(ReadLang {
                lang: "ja".to_owned(),
                is_known: true,
            }),
            maybe_langs: Vec::new(),
            title: None,
            maybe_foil: false,
            is_foil: false,
            maybe_token: true,
            name_distance: None,
            card: None,
            proxies: Vec::new(),
        };
        let reading = BatchReading::of(&decision);
        assert_eq!(reading.why, "NeedsAnotherFrame");
        assert_eq!(reading.lang.as_deref(), Some("ja"));
        assert!(reading.by_choice && reading.maybe_token && reading.options.is_empty());
        // O que a leva velha não tem vale o padrão.
        let old = r#"{"why":"X","by_choice":false,"maybe_foil":false,"maybe_token":false}"#;
        assert!(serde_json::from_str::<BatchReading>(old).is_ok());
    }

    /// Texto que a primeira versão da leva gravou, de antes dos campos da tela. Ele também
    /// volta ao banco igual, e a carta não parece mudada.
    #[test]
    fn a_reading_of_the_first_version() {
        let old = r#"{"why":"TwinPrintings","by_choice":false,"lang":"en","maybe_foil":true,"maybe_token":false,"options":[["neo","10"],["pneo","10p"]],"has_more":true}"#;
        let reading: BatchReading = serde_json::from_str(old).unwrap();
        assert_eq!((&reading.defaults, &reading.asking), (&None, &None));
        assert_eq!((&reading.proxy, reading.proxies()), (&None, Vec::new()));
        assert!(!reading.is_proxy_chosen);
        assert!(reading.against.is_empty() && reading.same_as.is_none());
        assert_eq!(reading.unbroken_from, None);
        assert_eq!(reading.options.len(), 2);
        assert_eq!(serde_json::to_string(&reading).unwrap(), old);
    }

    #[test]
    fn the_proxy_marks_come_back() {
        let mark = |sign, clue, number: &str| ProxyMark {
            set: "por".to_owned(),
            number: number.to_owned(),
            sign,
            clue,
        };
        let mut reading = BatchReading::default();
        let doubt = mark(ProxySign::Doubt, ProxyClue::ModernFooter, "195");
        let certain = mark(ProxySign::Certain, ProxyClue::Printed, "195");
        reading.add_proxy(doubt.clone());
        assert!(!reading.has_certain_proxy());
        reading.add_proxy(certain.clone());
        // O mesmo aviso, de novo, não muda a leitura.
        reading.add_proxy(certain.clone());
        assert_eq!(
            reading.proxy.as_deref(),
            Some("Doubt ModernFooter por 195\nCertain Printed por 195")
        );
        assert!(reading.has_certain_proxy());
        assert_eq!(reading.proxies(), [doubt, certain.clone()]);
        // O que outra versão gravou não atrapalha o resto.
        let text = "Certain Printed por 195\nMaybe Printed por 1\nCertain\nDoubt Smell por 2";
        assert_eq!(marks_from(text), [certain]);
        assert_eq!(marks_text(&[]), None);
    }

    /// A leva guardada antes de haver a pergunta do idioma.
    #[test]
    fn an_older_reading_still_opens() {
        let text = r#"{"why":"FooterAndName","by_choice":false,"maybe_foil":false,"maybe_token":false,"defaults":{"condition":"NearMint","finish":"Nonfoil","lang":"en","proxy":false,"no_promos":false,"set":null},"asking":{"what":"Proxy","finish":"Nonfoil"}}"#;
        let reading: BatchReading = serde_json::from_str(text).unwrap();
        assert_eq!(reading.maybe_langs, Vec::<String>::new());
        assert_eq!(reading.asking.unwrap().what, Some(AskWhat::Proxy));
        let text = serde_json::to_string(&AskWhat::Lang).unwrap();
        assert_eq!(text, r#""Lang""#);
    }

    #[test]
    fn the_point_of_the_question_comes_back() {
        let reading = BatchReading {
            defaults: Some(BatchDefaults {
                proxy: true,
                ..BatchDefaults::default()
            }),
            asking: Some(BatchAsking {
                what: Some(AskWhat::Finish),
                finish: Some(CardFinish::Foil),
            }),
            against: vec![3, 5],
            unbroken_from: Some(2),
            same_as: Some(BatchSame {
                no: 4,
                name: None,
                print: None,
            }),
            ..BatchReading::default()
        };
        let text = serde_json::to_string(&reading).unwrap();
        assert_eq!(
            serde_json::from_str::<BatchReading>(&text).unwrap(),
            reading
        );
        // O nome gravado não muda depois de publicado.
        assert!(text.contains(r#""what":"Finish""#), "{text}");
        assert!(text.contains(r#""same_as":{"no":4}"#), "{text}");
        // A versão anterior gravava também quantas vezes a carta passou.
        let old = r#"{"what":"Finish","finish":"Foil","repeats":2}"#;
        assert_eq!(
            Some(serde_json::from_str::<BatchAsking>(old).unwrap()),
            reading.asking
        );
        assert_eq!(
            serde_json::from_str::<BatchAsking>("{}").unwrap(),
            BatchAsking::default()
        );
    }
}
