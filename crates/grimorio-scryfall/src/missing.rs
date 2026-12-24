//! As fichas que faltam: as cartas do backup e da conta trazem a impressão, e quase nada dela.

use grimorio_core::decks::Printing;
use grimorio_core::import::is_scryfall_id;
use grimorio_core::search::{
    LearnedPrinting, Listed, MissingCards, MissingPrinting, Progress, SearchError, UnknownPrinting,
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
/// Isolar um id recusado custa uns 14 pedidos. Depois de tantos seguidos, sem nenhuma resposta
/// boa entre eles, um pedido com cartas que o aparelho já tem diz de quem é a culpa.
const MANY_REFUSED: usize = 10;
/// Quantas dessas cartas pedir: uma delas pode ter saído do Scryfall.
const CONTROLS: u32 = 3;

/// Um id pedido e, se a carta veio, se ela é só digital e a ficha que se leu.
type Found<'a> = (&'a MissingPrinting, Option<(bool, Option<Printing>)>);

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
    // O Scryfall recusaria o lote inteiro por causa deles.
    let (missing, malformed): (Vec<_>, Vec<_>) = missing
        .into_iter()
        .partition(|card| is_scryfall_id(&card.id));
    if !malformed.is_empty() {
        let malformed = malformed.iter();
        let malformed = malformed.map(|card| unknown(card, "id fora do formato"));
        match mark(inner, malformed.collect(), &mut left).await {
            Ok(()) => {
                let done = total - left;
                progress(Progress { done, total });
            }
            Err(why) => {
                return MissingCards {
                    left,
                    error: Some(why),
                };
            }
        }
    }
    let mut batches = Batches::new(missing.chunks(BATCH).map(<[_]>::to_vec).collect());
    // Os recusados sozinhos, desde a última resposta boa. É ela, ou o fim, que os anota: se
    // todo pedido é recusado, a culpa não é deles.
    let mut refused = Vec::new();
    let mut last = None;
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
                    last = Some(why);
                    if !refused.len().is_multiple_of(MANY_REFUSED) {
                        continue;
                    }
                    match is_answering(inner, &is_last).await {
                        // A culpa é dos ids.
                        Ok(Some(true)) => {
                            let bad = std::mem::take(&mut refused);
                            if let Err(why) = mark(inner, bad, &mut left).await {
                                error = Some(why);
                                break;
                            }
                            let done = total - left;
                            progress(Progress { done, total });
                        }
                        // Aparelho sem ficha nenhuma: uma resposta boa, se houver, está do
                        // outro lado da lista. Ids ruins podem ser vizinhos.
                        Ok(None) if refused.len() == MANY_REFUSED => batches.turn(),
                        Ok(_) => break,
                        Err(_) if !is_last() => break,
                        Err(why) => {
                            error = Some(why);
                            break;
                        }
                    }
                }
                Err(why) => {
                    error = Some(why);
                    break;
                }
            },
        }
    }
    if refused.len() >= MANY_REFUSED {
        // Nenhuma resposta boa diz que a culpa é dos ids.
        error = error.or(last);
    } else if !refused.is_empty() {
        match mark(inner, refused, &mut left).await {
            Ok(()) => {
                let done = total - left;
                progress(Progress { done, total });
            }
            Err(why) => error = Some(why),
        }
    }
    MissingCards { left, error }
}

/// Anota estes sem ficha e desconta de `left`.
async fn mark(
    inner: &Inner,
    without: Vec<UnknownPrinting>,
    left: &mut usize,
) -> Result<(), SearchError> {
    let answered = without.len();
    let saved = inner.known.learn(Vec::new(), without).await;
    saved.map_err(|error| broken(&error))?;
    *left -= answered;
    Ok(())
}

/// O Scryfall ainda manda as cartas que o aparelho já tem? `None` se ele não tem nenhuma. A
/// recusa e a carta que não se lê dizem que o defeito é do pedido, ou que o Scryfall mudou.
async fn is_answering(
    inner: &Inner,
    is_wanted: &dyn Fn() -> bool,
) -> Result<Option<bool>, SearchError> {
    let ids = inner.known.with_data(CONTROLS).await;
    let ids = ids.map_err(|error| broken(&error))?;
    if ids.is_empty() {
        return Ok(None);
    }
    let ids: Vec<_> = ids.iter().map(|id| json!({ "id": id })).collect();
    let body = json!({ "identifiers": ids }).to_string();
    let path = "/cards/collection";
    match inner.client.post_behind(path, body, is_wanted).await {
        Ok(text) => {
            let page = Page::read(&text);
            let is_read = |page: Page| page.data.iter().any(|card| card.printing().is_some());
            Ok(Some(page.is_ok_and(is_read)))
        }
        Err(Failure::Refused(_)) => Ok(Some(false)),
        Err(Failure::Down(error)) => Err(error),
    }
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
    let of = |card: &MissingPrinting| {
        let found = page.data.iter().find(|found| found.id == card.id)?;
        Some((found.is_digital(), found.printing()))
    };
    let found: Vec<Found> = cards.iter().map(|card| (card, of(card))).collect();
    let others = others(inner, &found).await;
    let mut printings = Vec::new();
    let mut without = std::mem::take(refused);
    for (card, found) in found {
        // Também a digital e a ficha de criatura: se o usuário a tem, ela precisa dos dados.
        let why = if let Some((is_digital, printing)) = found {
            match printing.filter(|printing| !printing.oracle_id.trim().is_empty()) {
                None => "sem oracle_id",
                Some(_) if others.contains(&card.id) => "a ficha é de outra carta",
                Some(printing) => {
                    printings.push(LearnedPrinting {
                        printing,
                        is_digital,
                    });
                    continue;
                }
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

/// Os ids cuja ficha não é da carta que as linhas dizem. O aplicativo antigo trocava a edição
/// sem trocar o nome: "Raio" pode estar numa impressão em inglês. Por isso o nome que não está
/// na ficha só a recusa quando o índice diz que ele é de outra carta.
async fn others(inner: &Inner, found: &[Found<'_>]) -> Vec<String> {
    let mut asked = Vec::new();
    let mut names = Vec::new();
    for (card, found) in found {
        let Some((_, Some(printing))) = found else {
            continue;
        };
        let is_there = |name: &String| matches(printing, &Wanted::new(name)).is_some();
        if !card.names.iter().any(is_there) {
            asked.push((card, &printing.oracle_id));
            names.extend(card.names.iter().cloned());
        }
    }
    if names.is_empty() {
        return Vec::new();
    }
    // De uma vez: cada chamada percorre o índice inteiro.
    let mut listed = inner
        .index
        .by_names(names)
        .await
        .unwrap_or_default()
        .into_iter();
    asked.retain(|(card, oracle_id)| {
        let listed: Vec<_> = listed.by_ref().take(card.names.len()).flatten().collect();
        let is_same = |other: &Listed| other.printing.oracle_id == **oracle_id;
        !listed.is_empty() && !listed.iter().any(is_same)
    });
    asked.into_iter().map(|(card, _)| card.id.clone()).collect()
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
