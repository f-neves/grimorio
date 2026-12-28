//! Quais leituras da leva podem ser a mesma carta outra vez. É conta sobre o que a leva é agora, e
//! não sobre o que aconteceu: refaz-se inteira a cada mudança.

use super::{Entry, find};
use crate::scan::CardState;

/// A própria ou, se ela é a mesma de outra, a do fim da corrente. `None` se a outra sumiu, ou se a
/// corrente dá volta.
fn root(entries: &[Entry], mut at: usize) -> Option<usize> {
    for _ in 0..entries.len() {
        let entry = &entries[at];
        if !matches!(entry.state, Some(CardState::Same(_))) {
            return Some(at);
        }
        at = find(entries, *entry.against.first()?).ok()?;
    }
    None
}

/// Era a mesma de uma que já não tem cópia, sumiu ou é outra carta?
pub(super) fn is_loose(entries: &[Entry], at: usize) -> bool {
    let entry = &entries[at];
    let holds = |other: usize| {
        let other = &entries[other];
        let is_other = entry.name.is_some() && other.name.is_some() && entry.name != other.name;
        other.is_kept() && !is_other
    };
    matches!(entry.state, Some(CardState::Same(_))) && !root(entries, at).is_some_and(holds)
}

/// As de antes que esta pode ser outra vez: as iguais logo antes dela, até uma que com certeza é
/// outra carta, e as duas anteriores, mesmo com outra no meio, se a câmera não ficou vazia.
fn rivals(entries: &[Entry], at: usize) -> Vec<usize> {
    let me = &entries[at];
    // A que é a mesma de outra vale também pelo que se leu da outra.
    let is_like = |one: usize| {
        let root = root(entries, one).map(|root| &entries[root]);
        me.is_twin(&entries[one]) || root.is_some_and(|root| me.is_twin(root))
    };
    let is_near = |one: &usize| is_like(*one) || !entries[*one].is_certain();
    let near = (0..at).rev().take_while(is_near);
    let is_unbroken = |one: &usize| {
        let from = me.read.unbroken_from;
        from.is_some_and(|from| entries[*one].no >= from)
    };
    let last_two = (at.saturating_sub(2)..at).filter(is_unbroken);
    let mut found = Vec::new();
    for one in near.chain(last_two) {
        if is_like(one)
            && let Some(one) = root(entries, one)
            && one != at
            && !found.contains(&one)
        {
            found.push(one);
        }
    }
    found
}

/// De cada leitura, as outras da leva que ela pode ser outra vez sem a pessoa ter dito. De cada par,
/// a dúvida é da que ainda não está na coleção ou, se as duas estão, da de depois.
pub(super) fn doubts(entries: &[Entry]) -> Vec<Vec<u64>> {
    let mut doubts = vec![Vec::new(); entries.len()];
    // A resposta fala da carta física: não muda com a edição que se corrige.
    let has_told = |one: usize, other: usize| {
        let mut told = entries[one].against.iter();
        told.any(|no| find(entries, *no).ok().and_then(|at| root(entries, at)) == Some(other))
    };
    let is_open = |entry: &Entry| {
        let is_asked = matches!(entry.state, Some(CardState::Ask(_) | CardState::Twin(_)));
        is_asked || entry.has_copy()
    };
    for (at, entry) in entries.iter().enumerate() {
        if !is_open(entry) {
            continue;
        }
        for other in rivals(entries, at) {
            if has_told(at, other) || has_told(other, at) {
                continue;
            }
            let rival = &entries[other];
            if !entry.is_inside() || rival.is_inside() && rival.has_copy() {
                doubts[at].push(rival.no);
            } else if is_open(rival) {
                doubts[other].push(entry.no);
            }
        }
    }
    doubts
}
