//! O limite de cópias do formato num deck: quanto entra de cada pedido, e o que fica de fora.
//!
//! O banco e a tela cortam pela mesma conta. A tela mostra a mudança antes de a gravação voltar, e
//! tem de mostrar o que o banco vai deixar.

use std::collections::{BTreeMap, BTreeSet};

use crate::deck_import::CardZone;
use crate::decks::{DeckCard, LeftOut, group_cards, line_key};
use crate::format_rules::CopyLimit;

/// O limite vale neste pedido?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyRule<'a> {
    /// O do formato do deck. Deck sem formato não tem limite, mas a carta pode ter o dela.
    Format(Option<&'a str>),
    /// O pedido não passa pela regra: tirar, marcar proxy, etiquetar, restaurar backup e trazer da
    /// conta. Entra tudo.
    Ignored,
}

/// Quantas cópias de um pedido entraram, e quantas não couberam.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Part {
    /// A linha pedida. A quantidade dela não conta.
    pub(crate) card: DeckCard,
    pub(crate) entered: u32,
    pub(crate) left_out: u32,
}

/// O que não coube, uma vez por carta, na ordem do pedido. `cards` é o deck como ficou. As cópias que
/// vão para o maybeboard não contam como as que entraram.
pub(crate) fn sum_parts(rule: CopyRule<'_>, cards: &[DeckCard], parts: &[Part]) -> Vec<LeftOut> {
    if parts.iter().all(|part| part.left_out == 0) {
        return Vec::new();
    }
    let asked = parts.iter().map(|part| &part.card);
    let all: Vec<_> = asked.chain(cards).collect();
    let keys: Vec<_> = all.iter().map(|card| card.key()).collect();
    let groups = group_cards(&keys);
    let mut found: Vec<LeftOut> = Vec::new();
    let mut places = BTreeMap::new();
    let cut = parts.iter().zip(&groups);
    let cut: BTreeSet<_> = cut
        .filter(|(part, _)| part.left_out > 0)
        .map(|(_, at)| at)
        .collect();
    for (part, group) in parts.iter().zip(&groups) {
        if !cut.contains(group) || places.contains_key(group) {
            continue;
        }
        let same = all.iter().zip(&groups).filter(|(_, other)| *other == group);
        let same: Vec<_> = same.map(|(card, _)| *card).collect();
        let CopyLimit::AtMost(limit) = limit_of(rule, &same) else {
            continue;
        };
        places.insert(*group, found.len());
        found.push(LeftOut {
            deck_id: part.card.deck_id.clone(),
            name: part.card.name.clone(),
            entered: 0,
            left_out: 0,
            limit,
        });
    }
    for (part, group) in parts.iter().zip(&groups) {
        if let Some(&at) = places.get(group) {
            let sum = &mut found[at];
            if part.card.zone != CardZone::Maybe {
                sum.entered = sum.entered.saturating_add(part.entered);
            }
            sum.left_out = sum.left_out.saturating_add(part.left_out);
        }
    }
    found
}

/// Quantas cópias da carta de `card` ainda cabem no deck. A gravação usa a mesma conta: a tela
/// sabe por ela se o "+" vale. `card` pode ser uma linha do deck ou uma por entrar
/// ([`crate::decks::NewDeckCard::line`]), e a quantidade e a zona dela não contam. O maybeboard não tem limite,
/// e não gasta o das outras zonas.
pub fn room_for(rule: CopyRule<'_>, cards: &[DeckCard], card: &DeckCard) -> CopyLimit {
    let counted: Vec<_> = cards.iter().collect();
    room_among(rule, &counted, card)
}

pub(crate) fn room_among(rule: CopyRule<'_>, cards: &[&DeckCard], card: &DeckCard) -> CopyLimit {
    let cards = cards.iter().filter(|card| card.zone != CardZone::Maybe);
    let mut all: Vec<&DeckCard> = cards.copied().collect();
    all.push(card);
    let keys: Vec<_> = all.iter().map(|card| card.key()).collect();
    let groups = group_cards(&keys);
    let same = all.iter().zip(&groups);
    let same = same.filter(|(_, group)| groups.last() == Some(group));
    let mut same: Vec<_> = same.map(|(card, _)| *card).collect();
    let CopyLimit::AtMost(limit) = limit_of(rule, &same) else {
        return CopyLimit::Unlimited;
    };
    same.pop();
    let copies = same.iter().map(|card| card.quantity);
    let copies = copies.fold(0, u32::saturating_add);
    CopyLimit::AtMost(limit.saturating_sub(copies))
}

/// O limite de uma carta, por todas as linhas dela. Quem tem os dados da carta o sabe; a pendente
/// só tem o nome.
pub(crate) fn limit_of(rule: CopyRule<'_>, same: &[&DeckCard]) -> CopyLimit {
    let CopyRule::Format(format) = rule else {
        return CopyLimit::Unlimited;
    };
    let known = same.iter().find(|card| card.printing.is_some());
    let card = known.or(same.first());
    card.map_or(CopyLimit::Unlimited, |card| card.copy_limit(format))
}

/// Uma linha como uma mudança a deixa, depois do corte.
#[derive(Debug, Clone, PartialEq)]
pub struct Fitted {
    /// O lugar dela no deck.
    pub at: usize,
    pub line: DeckCard,
    /// Cópias que ficam na linha de antes, no maybeboard. Se há alguma, a de antes mantém o id, e
    /// `line` é outra.
    pub stays: u32,
}

/// Corta de cada mudança as cópias que não cabem no limite do formato. `edits` traz o lugar da linha
/// no deck e como ela ficaria, na ordem do pedido. A que o corte deixaria igual não volta.
///
/// Aumenta-se até onde cabe, e diminuir sempre vale. Ao sair do maybeboard vai o que cabe, e o resto
/// fica lá. A linha que vira outra carta e não cabe fica como estava, inteira; outra edição da mesma
/// carta sempre vale, e a pendente que se identifica também, porque já estava no deck.
pub fn fit_edits(
    rule: CopyRule<'_>,
    cards: &[DeckCard],
    edits: &[(usize, DeckCard)],
) -> (Vec<Fitted>, Vec<LeftOut>) {
    let is_counted = |card: &DeckCard| card.zone != CardZone::Maybe;
    let becomes_another = |old: &DeckCard, new: &DeckCard| {
        let is_other = old.oracle_id.is_some() && old.oracle_id != new.oracle_id;
        is_other && old.printing_id != new.printing_id && is_counted(new)
    };
    // As cópias que a mudança não acrescenta ao deck.
    let kept = |old: &DeckCard, new: &DeckCard| {
        if !is_counted(new) {
            new.quantity
        } else if is_counted(old) && !becomes_another(old, new) {
            new.quantity.min(old.quantity)
        } else {
            0
        }
    };
    let edited: BTreeSet<usize> = edits.iter().map(|(at, _)| *at).collect();
    // As que não viram outra carta. Voltam a ocupar o lugar delas, e a conta recomeça.
    let mut refused = BTreeSet::new();
    'again: loop {
        let all = cards.iter().enumerate();
        let same = all.filter(|(at, _)| !edited.contains(at) || refused.contains(at));
        let mut now: Vec<DeckCard> = same.map(|(_, card)| card.clone()).collect();
        for (at, new) in edits.iter().filter(|(at, _)| !refused.contains(at)) {
            let quantity = kept(&cards[*at], new);
            if quantity > 0 {
                now.push(DeckCard {
                    quantity,
                    ..new.clone()
                });
            }
        }
        let (mut fitted, mut parts) = (Vec::new(), Vec::new());
        for (at, new) in edits {
            let old = &cards[*at];
            if refused.contains(at) {
                parts.push(Part {
                    card: new.clone(),
                    entered: 0,
                    left_out: new.quantity,
                });
                continue;
            }
            let kept = kept(old, new);
            let wanted = new.quantity - kept;
            let mut entered = wanted;
            if wanted > 0
                && let CopyLimit::AtMost(room) = room_for(rule, &now, new)
            {
                entered = wanted.min(room);
            }
            if entered < wanted && becomes_another(old, new) {
                refused.insert(*at);
                continue 'again;
            }
            parts.push(Part {
                card: new.clone(),
                entered,
                left_out: wanted - entered,
            });
            now.push(DeckCard {
                quantity: entered,
                ..new.clone()
            });
            let is_leaving = !is_counted(old) && is_counted(new);
            let line = DeckCard {
                quantity: kept + entered,
                ..new.clone()
            };
            let is_lost = entered < wanted && (line == *old || line.quantity == 0);
            if !is_lost {
                fitted.push(Fitted {
                    at: *at,
                    line,
                    stays: if is_leaving { wanted - entered } else { 0 },
                });
            }
        }
        let left_out = sum_parts(rule, &now, &parts);
        return (fitted, left_out);
    }
}

/// Quanto entra de cada linha de `asked`, a lista que se importa num deck: corta o que não cabe no
/// limite do formato, do fim para o começo. `found` diz de que carta é cada linha, primeiro as de
/// `asked` e depois as de `current`, que são as do deck.
///
/// A lista diz quanto a carta tem em cada zona: as linhas do deck na zona citada contam por ela, e
/// as das outras zonas ficam. O que a carta já tinha no deck é dela, ainda que passe do limite. O que
/// a zona já tinha e a lista mantém se reserva primeiro, começando pela linha idêntica: só o resto
/// se reparte pela ordem da lista. Assim, a que não pede menos não perde cópia nenhuma.
pub fn fit_list(
    rule: CopyRule<'_>,
    asked: &[DeckCard],
    current: &[DeckCard],
    found: &[usize],
) -> (Vec<u32>, Vec<LeftOut>) {
    let mut quantities: Vec<_> = asked.iter().map(|card| card.quantity).collect();
    let all: Vec<_> = asked.iter().chain(current).collect();
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (at, group) in same_cards(&all, found).into_iter().enumerate() {
        if all[at].zone != CardZone::Maybe {
            groups.entry(group).or_default().push(at);
        }
    }
    let mut left_out = Vec::new();
    for places in groups.values().filter(|places| places[0] < asked.len()) {
        let same: Vec<_> = places.iter().map(|&at| all[at]).collect();
        let CopyLimit::AtMost(limit) = limit_of(rule, &same) else {
            continue;
        };
        let (new, old): (Vec<usize>, Vec<usize>) = places.iter().partition(|&&at| at < asked.len());
        let fitted = share(limit, &all, &new, &old, |at| {
            (all[at].zone.code(), found[at])
        });
        let mut sums = LeftOut {
            deck_id: all[new[0]].deck_id.clone(),
            name: all[new[0]].name.clone(),
            entered: 0,
            left_out: 0,
            limit,
        };
        for (at, entered) in fitted {
            sums.entered = sums.entered.saturating_add(entered);
            let rest = all[at].quantity - entered;
            sums.left_out = sums.left_out.saturating_add(rest);
            quantities[at] = entered;
        }
        if sums.left_out > 0 {
            left_out.push((new[0], sums));
        }
    }
    left_out.sort_by_key(|(at, _)| *at);
    let left_out = left_out.into_iter().map(|(_, left)| left);
    (quantities, left_out.collect())
}

/// Reparte entre as linhas `new` da lista as cópias de uma carta, das quais `old` são as linhas do
/// deck. `place` diz a zona e a carta de cada linha.
fn share<P: Ord>(
    limit: u32,
    all: &[&DeckCard],
    new: &[usize],
    old: &[usize],
    place: impl Fn(usize) -> P,
) -> BTreeMap<usize, u32> {
    let count = |at: usize| u64::from(all[at].quantity);
    let mut asked: BTreeMap<P, u64> = BTreeMap::new();
    for &at in new {
        *asked.entry(place(at)).or_default() += count(at);
    }
    let had: u64 = old.iter().map(|&at| count(at)).sum();
    let mut free = had.max(u64::from(limit));
    // O que cada zona citada já tinha e a lista mantém, e as cópias de cada linha dela.
    let mut kept: BTreeMap<P, u64> = BTreeMap::new();
    let mut lines: BTreeMap<String, u64> = BTreeMap::new();
    for &at in old {
        if let Some(asked) = asked.get(&place(at)) {
            let kept = kept.entry(place(at)).or_default();
            let more = count(at).min(asked - *kept);
            *kept += more;
            free -= more;
            *lines.entry(line_key(all[at])).or_default() += count(at);
        } else {
            free -= count(at);
        }
    }
    let mut fitted = BTreeMap::new();
    for &at in new {
        let mut own = 0;
        if let (Some(kept), Some(line)) =
            (kept.get_mut(&place(at)), lines.get_mut(&line_key(all[at])))
        {
            let mut room = (*kept).min(*line);
            own = take(&mut room, all[at].quantity);
            *kept -= u64::from(own);
            *line -= u64::from(own);
        }
        fitted.insert(at, own);
    }
    for (&at, entered) in &mut fitted {
        if let Some(kept) = kept.get_mut(&place(at)) {
            *entered += take(kept, all[at].quantity - *entered);
        }
        *entered += take(&mut free, all[at].quantity - *entered);
    }
    fitted
}

/// Os lugares em `cards`, o deck como ficou, das linhas das cartas de que alguma cópia ficou de fora.
/// `asked` são as linhas pedidas. A gravação as devolve mesmo quando não mudaram: a tela pode estar
/// com um número velho.
pub fn places_of_left_out(
    cards: &[DeckCard],
    asked: &[DeckCard],
    left_out: &[LeftOut],
) -> Vec<usize> {
    if left_out.is_empty() {
        return Vec::new();
    }
    let is_cut = |card: &&DeckCard| left_out.iter().any(|left| left.name == card.name);
    let refused: Vec<_> = asked.iter().filter(is_cut).collect();
    let keys: Vec<_> = refused
        .iter()
        .copied()
        .chain(cards)
        .map(DeckCard::key)
        .collect();
    let groups = group_cards(&keys);
    let (cut, own) = groups.split_at(refused.len());
    // A linha que viraria essa carta também: ela ficou como estava.
    let is_asked = |at: usize| refused.iter().any(|card| card.id == cards[at].id);
    let own = own.iter().enumerate();
    own.filter(|(at, group)| cut.contains(group) || is_asked(*at))
        .map(|(at, _)| at)
        .collect()
}

/// De que carta é cada linha: as que o limite conta juntas, e as que a importação junta.
fn same_cards(all: &[&DeckCard], found: &[usize]) -> Vec<usize> {
    let keys: Vec<_> = all.iter().map(|card| card.key()).collect();
    let mut groups = group_cards(&keys);
    let mut firsts = BTreeMap::new();
    for (at, card) in found.iter().enumerate() {
        let first = groups[*firsts.entry(card).or_insert(at)];
        let own = groups[at];
        if own != first {
            for group in &mut groups {
                if *group == own {
                    *group = first;
                }
            }
        }
    }
    groups
}

/// Tira de `from` até `wanted` cópias e diz quantas tirou.
pub fn take(from: &mut u64, wanted: u32) -> u32 {
    let taken = u32::try_from(*from).unwrap_or(u32::MAX).min(wanted);
    *from -= u64::from(taken);
    taken
}
