//! A leva: as cartas que passaram pela câmera, na ordem, e o que cada uma pôs na coleção. É só
//! deste aparelho, e fechar o aplicativo não a perde.

use serde::{Deserialize, Serialize};

use crate::collection::{CollectionCard, CollectionCardId, CollectionWritten, LocationId};
use crate::csv::{CardCondition, CardFinish};
use crate::scan::{Decision, Outcome};
use crate::storage::Reply;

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
    /// `None` na leva misturada, em que a tela pergunta.
    pub finish: Option<CardFinish>,
    /// O idioma de quando não deu para ler.
    pub lang: Option<String>,
    pub proxy: bool,
    /// A pessoa garante que não há promo nem carta da The List.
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
    /// Resolvida. Com zero cópias, a pessoa a tirou.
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

/// O que o leitor disse da carta. Fica gravado como veio, para a conta dos erros dele.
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
    pub maybe_foil: bool,
    pub maybe_token: bool,
    /// As opções da pergunta, na ordem: edição e número no Scryfall. A tela as relê do índice.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<(String, String)>,
    #[serde(default)]
    pub has_more: bool,
}

impl BatchReading {
    pub fn of(decision: &Decision) -> Self {
        let (options, has_more) = match &decision.outcome {
            Outcome::AskPrint { prints, has_more } => {
                let pairs = prints.iter();
                let pairs = pairs.map(|print| (print.set.clone(), print.number.clone()));
                (pairs.collect(), *has_more)
            }
            _ => (Vec::new(), false),
        };
        Self {
            why: format!("{:?}", decision.why),
            by_choice: decision.by_choice,
            lang: decision.lang.as_ref().map(|read| read.lang.clone()),
            maybe_foil: decision.maybe_foil,
            maybe_token: decision.maybe_token,
            options,
            has_more,
        }
    }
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchAsk {
    /// O lugar dela na leva. Só cresce, e não recomeça quando o leitor reabre.
    pub no: u32,
    /// A [`BatchCard::rev`] que a tela viu. `None` na carta nova.
    pub seen: Option<u32>,
    pub step: BatchStep,
    /// O nome para a lista, se já se sabe.
    pub name: Option<String>,
    pub reading: BatchReading,
    pub entry: Option<BatchEntry>,
    /// Quantas cópias a carta passa a ter na coleção, ao todo. Só com [`BatchStep::In`].
    pub copies: u32,
    /// O leitor decidiu sozinho. Só conta na primeira vez que a carta é gravada.
    pub is_auto: bool,
    /// A pessoa disse sim a [`Kept::LineTouched`] ou a [`Kept::LineGone`], e isto é o que a
    /// pergunta mostrou. Se já não é assim, ela se repete. Vale só para este pedido.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take_anyway: Option<LineSeen>,
}

/// A linha como a pergunta a mostrou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineSeen {
    /// A de [`Kept::LineTouched`], com as cópias que tinha.
    Here {
        line: CollectionCardId,
        quantity: u32,
    },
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
    /// O que o leitor deu sem a pessoa responder. Não muda com a correção.
    pub auto: Option<BatchEntry>,
    /// Quando a pessoa conferiu, em milissegundos desde 1970.
    pub checked_at: Option<i64>,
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
pub trait BatchStore {
    /// A leva aberta, se há uma.
    fn open(&self) -> Reply<Option<BatchRead>>;
    /// Começa uma leva. Com o id de uma que já existe, devolve-a como está, ainda que fechada.
    fn start(&self, batch: BatchId, defaults: BatchDefaults) -> Reply<BatchStarted>;
    /// Vale das próximas cartas em diante.
    fn set_defaults(&self, batch: BatchId, defaults: BatchDefaults) -> Reply<Batch>;
    /// Deixa a carta como o pedido diz, e a coleção junto. O pedido é o estado, e não a mudança:
    /// repetido, não faz mais nada.
    fn keep(&self, batch: BatchId, card: BatchAsk) -> Reply<Kept>;
    /// Fecha a leva. `is_checked` diz que a pessoa conferiu todas as que entraram sozinhas.
    fn close(&self, batch: BatchId, is_checked: bool) -> Reply<Batch>;
}

#[cfg(test)]
mod tests {
    use super::{BatchReading, BatchStep};
    use crate::scan::{Decision, Outcome, ReadLang, Why};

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
            lang: Some(ReadLang {
                lang: "ja".to_owned(),
                is_known: true,
            }),
            maybe_foil: false,
            maybe_token: true,
            name_distance: None,
        };
        let reading = BatchReading::of(&decision);
        assert_eq!(reading.why, "NeedsAnotherFrame");
        assert_eq!(reading.lang.as_deref(), Some("ja"));
        assert!(reading.by_choice && reading.maybe_token && reading.options.is_empty());
        // O que a leva velha não tem vale o padrão.
        let old = r#"{"why":"X","by_choice":false,"maybe_foil":false,"maybe_token":false}"#;
        assert!(serde_json::from_str::<BatchReading>(old).is_ok());
    }
}
