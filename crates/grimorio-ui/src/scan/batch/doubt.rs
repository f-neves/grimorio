//! Quais leituras da leva podem ser a mesma carta outra vez. É conta sobre o que a leva é agora, e
//! não sobre o que aconteceu: refaz-se inteira a cada mudança.

use grimorio_core::{batch::BatchSame, scan::Print};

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
        at = find(entries, entry.same_as.as_ref()?.no).ok()?;
    }
    None
}

/// Era a mesma de uma que já não tem cópia, sumiu ou já não é a carta que a pessoa viu?
pub(super) fn is_loose(entries: &[Entry], at: usize) -> bool {
    let entry = &entries[at];
    if !matches!(entry.state, Some(CardState::Same(_))) {
        return false;
    }
    let holds = |same: &BatchSame| {
        let other = find(entries, same.no).ok();
        other.is_some_and(|other| is_still(entry, same, &entries[other]))
    };
    let root = root(entries, at);
    !root.is_some_and(|root| entries[root].is_kept()) || !entry.same_as.as_ref().is_some_and(holds)
}

/// A outra ainda é a carta que era quando a pessoa disse que esta é a mesma?
fn is_still(me: &Entry, was: &BatchSame, other: &Entry) -> bool {
    let BatchSame { name, print, .. } = other.identity();
    if was.print.is_some() {
        // A impressão já diz que carta é.
        return print == was.print;
    }
    if was.name.is_some() && was.name != name {
        return false;
    }
    let Some((set, number)) = print else {
        return true;
    };
    // Só agora se sabe a impressão dela: tem de ser uma das que esta podia ser.
    let has_print = |one: &Print| one.set == set && one.number == number;
    let is_only_named = me.prints().next().is_none() && !me.read.has_more();
    me.prints().any(has_print) || is_only_named && me.name == name
}

/// As de antes que esta pode ser outra vez: as iguais logo antes dela, até uma que com certeza é
/// outra carta, e todas desde que a câmera ficou vazia, mesmo com outra no meio. As recusadas, é como se
/// não estivessem ali.
fn rivals(entries: &[Entry], refused: &[u32], at: usize) -> Vec<usize> {
    let me = &entries[at];
    // A que é a mesma de outra vale também pelo que se leu da outra.
    let is_like = |one: usize| {
        let is_other = |root: &usize| *root != one;
        me.is_twin(&entries[one])
            || root(entries, one)
                .filter(is_other)
                .is_some_and(|root| me.is_twin(&entries[root]))
    };
    let is_near = |one: &usize| is_like(*one) || !entries[*one].is_certain();
    let is_kept = |one: &usize| !refused.contains(&entries[*one].no);
    let near = (0..at).rev().filter(is_kept).take_while(is_near);
    let from = me.read.unbroken_from;
    let from = from.map_or(at, |from| entries.partition_point(|one| one.no < from));
    let mut found = Vec::new();
    for one in near.chain((from..at).rev().filter(is_kept)) {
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
pub(super) fn doubts(entries: &[Entry], refused: &[u32]) -> Vec<Vec<u32>> {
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
        for other in rivals(entries, refused, at) {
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
