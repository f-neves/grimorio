//! As fichas que faltam: as cartas do backup e da conta trazem a impressão, e quase nada dela.

use std::collections::BTreeSet;

use grimorio_core::search::{MissingCards, Progress, SearchError};
use serde::Deserialize;
use serde_json::json;

use crate::Inner;
use crate::card::Card;
use crate::client::Failure;

/// O Scryfall aceita até 75 por pedido.
const BATCH: usize = 75;

#[derive(Deserialize)]
struct Found {
    data: Vec<Card>,
    /// Os pedidos que ele não reconhece, como foram.
    #[serde(default)]
    not_found: Vec<Id>,
}

#[derive(Deserialize)]
struct Id {
    id: Option<String>,
}

pub(crate) async fn fetch(inner: &Inner, progress: &dyn Fn(Progress)) -> MissingCards {
    let turn = inner.fetches.get().wrapping_add(1);
    inner.fetches.set(turn);
    let ids = match inner.known.missing().await {
        Ok(ids) => ids,
        Err(error) => {
            return MissingCards {
                left: 0,
                error: Some(SearchError::Failed(error.to_string())),
            };
        }
    };
    let total = ids.len();
    let mut left = total;
    let mut error = None;
    progress(Progress { done: 0, total });
    for ids in ids.chunks(BATCH) {
        // Outra chamada começou, com a lista de agora.
        if inner.fetches.get() != turn {
            break;
        }
        match ask(inner, ids).await {
            Ok(answered) => left -= answered,
            // Um lote que não se entende não segura os outros. Dois são a rede, ou o Scryfall.
            Err(Failure::Refused(refused)) if error.is_none() => error = Some(refused),
            Err(failure) => {
                error = Some(failure.into());
                break;
            }
        }
        let done = total - left;
        progress(Progress { done, total });
    }
    MissingCards { left, error }
}

/// Pede um lote e o grava. Diz quantos dos ids tiveram resposta.
async fn ask(inner: &Inner, ids: &[String]) -> Result<usize, Failure> {
    let asked: Vec<_> = ids.iter().map(|id| json!({ "id": id })).collect();
    let body = json!({ "identifiers": asked }).to_string();
    let path = "/cards/collection";
    let text = inner.client.post_behind(path, body).await?;
    // Resposta cortada não diz nada de carta nenhuma.
    let found: Found = serde_json::from_str(&text)
        .map_err(|error| Failure::Refused(SearchError::Failed(error.to_string())))?;
    let asked: BTreeSet<&String> = ids.iter().collect();
    // Também a digital e a ficha de criatura: se o usuário a tem, ela precisa dos dados.
    let mut printings: Vec<_> = found.data.iter().filter_map(Card::printing).collect();
    printings.retain(|printing| asked.contains(&printing.id));
    let unknown = found.not_found.into_iter().filter_map(|unknown| unknown.id);
    let unknown: Vec<_> = unknown.filter(|id| asked.contains(id)).collect();
    let answered: BTreeSet<_> = printings.iter().map(|p| &p.id).chain(&unknown).collect();
    let answered = answered.len();
    let saved = inner.known.learn(printings, unknown).await;
    saved.map_err(|error| Failure::Down(SearchError::Failed(error.to_string())))?;
    Ok(answered)
}
