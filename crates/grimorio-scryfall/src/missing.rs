//! As fichas que faltam: as cartas do backup e da conta trazem a impressão, e quase nada dela.

use grimorio_core::decks::Printing;
use grimorio_core::search::{
    LearnedPrinting, MissingCards, MissingPrinting, Progress, SearchError, UnknownPrinting,
};
use grimorio_core::storage::StoreError;
use serde::Deserialize;
use serde::de::IgnoredAny;
use serde_json::json;

use crate::Inner;
use crate::card::{Page, Wanted, matches};
use crate::client::Failure;
use crate::list::Batches;

/// O Scryfall aceita até 75 por pedido.
const BATCH: usize = 75;
/// Isolar um id recusado custa uns 14 pedidos. Tantos seguidos, sem nenhuma resposta boa entre
/// eles, é defeito do pedido ou mudança no Scryfall, e não dos ids.
const MOST_REFUSED: usize = 10;

pub(crate) async fn fetch(inner: &Inner, progress: &dyn Fn(Progress)) -> MissingCards {
    let turn = inner.fetches.get().wrapping_add(1);
    inner.fetches.set(turn);
    // Outra chamada encerra esta: começou depois, com a lista de então.
    let is_last = || inner.fetches.get() == turn;
    let missing = match inner.known.missing().await {
        Ok(missing) => missing,
        Err(error) => {
            return MissingCards {
                left: 0,
                error: Some(broken(&error)),
            };
        }
    };
    let total = missing.len();
    let mut left = total;
    let mut error = None;
    progress(Progress { done: 0, total });
    let mut batches = Batches::new(missing.chunks(BATCH).map(<[_]>::to_vec).collect());
    // Os recusados sozinhos, desde a última resposta boa. É ela, ou o fim, que os anota: se
    // todo pedido é recusado, a culpa não é deles.
    let mut refused = Vec::new();
    while is_last()
        && let Some(batch) = batches.next()
    {
        match ask(inner, &batch, &is_last, &mut refused).await {
            Ok(answered) => {
                left -= answered;
                let done = total - left;
                progress(Progress { done, total });
            }
            Err(_) if !is_last() => break,
            Err(failure) => match batches.refused(batch, failure) {
                Ok(None) => {}
                Ok(Some((card, why))) => {
                    refused.push(unknown(&card, "pedido recusado"));
                    if refused.len() == MOST_REFUSED {
                        error = Some(why);
                        break;
                    }
                }
                Err(why) => {
                    error = Some(why);
                    break;
                }
            },
        }
    }
    if (1..MOST_REFUSED).contains(&refused.len()) {
        let answered = refused.len();
        match inner.known.learn(Vec::new(), refused).await {
            Ok(()) => {
                left -= answered;
                let done = total - left;
                progress(Progress { done, total });
            }
            Err(why) => error = Some(broken(&why)),
        }
    }
    MissingCards { left, error }
}

/// Pede um lote e grava a resposta, com os `refused` de antes. Diz quantos ids gravou, com ficha
/// ou com o motivo de não haver uma.
async fn ask(
    inner: &Inner,
    cards: &[MissingPrinting],
    is_wanted: &dyn Fn() -> bool,
    refused: &mut Vec<UnknownPrinting>,
) -> Result<usize, Failure> {
    let asked: Vec<_> = cards.iter().map(|card| json!({ "id": card.id })).collect();
    let body = json!({ "identifiers": asked }).to_string();
    let path = "/cards/collection";
    let text = inner.client.post_behind(path, body, is_wanted).await?;
    let page = Page::read(&text).map_err(|error| {
        // Uma das cartas não se entende: sozinha, ela não prende as outras. A resposta cortada
        // não diz nada de carta nenhuma.
        if is_whole(&text) {
            Failure::Refused(error)
        } else {
            Failure::Down(error)
        }
    })?;
    let mut printings = Vec::new();
    let mut without = std::mem::take(refused);
    for card in cards {
        // Também a digital e a ficha de criatura: se o usuário a tem, ela precisa dos dados.
        let found = page.data.iter().find(|found| found.id == card.id);
        let why = if let Some(found) = found {
            let printing = found.printing();
            match printing.filter(|printing| !printing.oracle_id.trim().is_empty()) {
                None => "sem oracle_id",
                Some(printing) if is_it(inner, &printing, &card.names).await => {
                    printings.push(LearnedPrinting {
                        printing,
                        is_digital: found.is_digital(),
                    });
                    continue;
                }
                Some(_) => "a ficha é de outra carta",
            }
        } else if page
            .not_found
            .iter()
            .any(|no| no.id.as_ref() == Some(&card.id))
        {
            "o Scryfall não conhece"
        } else {
            "não veio na resposta"
        };
        without.push(unknown(card, why));
    }
    let answered = printings.len() + without.len();
    let saved = inner.known.learn(printings, without).await;
    saved.map_err(|error| Failure::Down(broken(&error)))?;
    Ok(answered)
}

/// A ficha é da carta que as linhas dizem? O aplicativo antigo trocava a edição sem trocar o
/// nome: "Raio" pode estar numa impressão em inglês. Por isso o nome que não está na ficha só a
/// recusa quando o índice diz que ele é de outra carta.
async fn is_it(inner: &Inner, printing: &Printing, names: &[String]) -> bool {
    let is_there = |name: &String| matches(printing, &Wanted::new(name)).is_some();
    if names.iter().any(is_there) {
        return true;
    }
    let found = inner.index.by_names(names.to_vec()).await;
    let found = found.unwrap_or_default().concat();
    let is_same = |other: &Printing| other.oracle_id == printing.oracle_id;
    found.is_empty() || found.iter().any(|listed| is_same(&listed.printing))
}

/// A resposta de uma lista, sem olhar as cartas.
#[derive(Deserialize)]
struct Whole {
    #[expect(dead_code, reason = "só interessa que esteja lá")]
    data: Vec<IgnoredAny>,
}

fn is_whole(text: &str) -> bool {
    serde_json::from_str::<Whole>(text).is_ok()
}

fn unknown(card: &MissingPrinting, reason: &str) -> UnknownPrinting {
    UnknownPrinting {
        id: card.id.clone(),
        reason: reason.to_owned(),
    }
}

fn broken(error: &StoreError) -> SearchError {
    SearchError::Failed(error.to_string())
}
