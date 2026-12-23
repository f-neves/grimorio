//! As fichas que faltam: as cartas do backup e da conta trazem a impressão, e quase nada dela.

use grimorio_core::decks::Printing;
use grimorio_core::import::uuid;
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
/// boa entre eles, a pergunta segue pelo outro lado da lista: ids ruins podem ser vizinhos.
const MANY_REFUSED: usize = 10;
/// Também do outro lado, é defeito do pedido ou mudança no Scryfall, e não dos ids.
const MOST_REFUSED: usize = 2 * MANY_REFUSED;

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
    let (missing, malformed): (Vec<_>, Vec<_>) =
        missing.into_iter().partition(|card| is_accepted(&card.id));
    if !malformed.is_empty() {
        let answered = malformed.len();
        let malformed = malformed.iter();
        let malformed = malformed.map(|card| unknown(card, "id fora do formato"));
        match inner.known.learn(Vec::new(), malformed.collect()).await {
            Ok(()) => {
                left -= answered;
                let done = total - left;
                progress(Progress { done, total });
            }
            Err(why) => {
                return MissingCards {
                    left,
                    error: Some(broken(&why)),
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
                    match refused.len() {
                        MANY_REFUSED => batches.turn(),
                        MOST_REFUSED => break,
                        _ => {}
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

/// O Scryfall só aceita UUID da versão 4, e recusa o pedido inteiro por causa de um que não é.
fn is_accepted(id: &str) -> bool {
    let has = |at: usize, wanted: &[u8]| id.as_bytes().get(at).is_some_and(|b| wanted.contains(b));
    uuid(id).is_some() && has(14, b"4") && has(19, b"89abAB")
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
