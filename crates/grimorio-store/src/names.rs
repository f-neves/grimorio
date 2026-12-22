//! De que carta é cada linha de uma importação (ADR 0007).
//!
//! A linha com edição sabe a carta dela. A que só tem nome é da única carta que o
//! aparelho conhece com aquele nome, em todas as impressões guardadas e nas linhas
//! do deck e da lista. Com mais de uma, fica à parte.
//!
//! Conhecer mais impressões pode levar uma linha a ficar à parte ou a achar a
//! carta que não achava, mas nunca de uma carta para outra: por isso o nome
//! inteiro só passa na frente da face quando uma linha do deck ou da lista o
//! exibe.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::decks::{CardKey, Printing, group_cards};
use rusqlite::Connection;

use crate::{Outcome, failed};

/// Uma linha, como a busca pela carta a vê.
pub(crate) struct Named<'a> {
    pub zone: usize,
    /// O nome exibido.
    pub name: &'a str,
    pub key: &'a CardKey,
    pub printing: Option<&'a Printing>,
}

impl Named<'_> {
    /// O exibido e o inglês. O impresso não entra: a edição dele pode sair do deck.
    pub(crate) fn shown(&self) -> CardKey {
        shown_key(self.name, self.printing)
    }
}

pub(crate) fn shown_key(name: &str, printing: Option<&Printing>) -> CardKey {
    let mut key = CardKey::new(name, None, None, None);
    if let Some(printing) = printing {
        key.add_name(&printing.name);
    }
    key
}

/// Um nome por que a carta é achada, e que ela só tem por uma linha o exibir.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Shown {
    /// Outra carta também tem o nome: perdê-lo mexeria nela. Vem primeiro.
    is_alone: bool,
    name: String,
    is_face: bool,
}

impl Shown {
    /// Já normalizado.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn is_in(&self, key: &CardKey) -> bool {
        let names = if self.is_face {
            key.faces()
        } else {
            key.names()
        };
        names.contains(&self.name)
    }
}

/// As cartas de cada nome, pelo número delas.
type Owners = BTreeMap<String, BTreeSet<usize>>;

fn owns(owners: &Owners, name: &str, card: usize) -> bool {
    owners.get(name).is_some_and(|cards| cards.contains(&card))
}

/// O que se sabe dos nomes que aparecem sem edição.
#[derive(Default)]
struct Names {
    /// Nas impressões guardadas.
    stored: [Owners; 2],
    /// Nas guardadas e nas linhas, inteiros e faces.
    all: [Owners; 2],
    /// Inteiros, exibidos numa linha com edição, ou o inglês dela.
    shown: Owners,
    /// As faces das pendentes, em qualquer zona.
    pending: Owners,
}

impl Names {
    /// As cartas que podem ser a de `name`. `pending` são as pendentes da zona que
    /// têm o nome como face.
    fn owners(&self, name: &str, pending: &BTreeSet<usize>) -> BTreeSet<usize> {
        let [whole, faces] = [0, 1].map(|kind| self.all[kind].get(name).cloned());
        let mut owners = whole.unwrap_or_default();
        if !self.shown.contains_key(name) {
            owners.extend(faces.unwrap_or_default());
            owners.extend(pending);
        }
        owners
    }
}

/// A carta de cada linha, em números que só servem para comparar, e os nomes que
/// cada linha exibe e não podem se perder.
pub(crate) struct Cards {
    pub cards: Vec<usize>,
    names: Names,
}

impl Cards {
    /// A carta de cada linha de `lines`.
    pub(crate) fn find(conn: &Connection, lines: &[Named<'_>]) -> Outcome<Self> {
        let (known, loose): (Vec<usize>, Vec<usize>) =
            (0..lines.len()).partition(|&at| lines[at].key.is_known());
        let keys: Vec<_> = known.iter().map(|&at| lines[at].key.clone()).collect();
        let mut cards = vec![0; lines.len()];
        let mut oracles = BTreeMap::new();
        for ((&at, card), key) in known.iter().zip(group_cards(&keys)).zip(&keys) {
            cards[at] = card;
            if let Some(oracle) = key.oracle_id() {
                oracles.insert(oracle.to_owned(), card);
            }
        }
        // A linha que só tem nome tem um nome só.
        let name_of = |at: usize| lines[at].key.names().first().map_or("", String::as_str);
        let mut numbers = Numbers(lines.len());
        let mut names = Names::default();
        for name in loose.iter().map(|&at| name_of(at)).collect::<BTreeSet<_>>() {
            for kind in [0, 1] {
                let mut owners = BTreeSet::new();
                for oracle in stored(conn, name, kind == 1)? {
                    owners.insert(*oracles.entry(oracle).or_insert_with(|| numbers.next()));
                }
                if !owners.is_empty() {
                    names.stored[kind].insert(name.to_owned(), owners);
                }
            }
        }
        names.all.clone_from(&names.stored);
        let wanted: BTreeSet<_> = loose.iter().map(|&at| name_of(at)).collect();
        let add = |to: &mut Owners, from: &[String], card| {
            for name in from.iter().filter(|name| wanted.contains(name.as_str())) {
                to.entry(name.clone()).or_default().insert(card);
            }
        };
        for &at in &known {
            add(&mut names.all[0], lines[at].key.names(), cards[at]);
            add(&mut names.all[1], lines[at].key.faces(), cards[at]);
            add(&mut names.shown, lines[at].shown().names(), cards[at]);
        }

        // As de duas faces primeiro: são também donas das faces.
        let mut apart = BTreeMap::new();
        let mut pending = BTreeMap::<(usize, &str), BTreeSet<usize>>::new();
        let (whole, single): (Vec<usize>, Vec<usize>) = loose
            .into_iter()
            .partition(|&at| !lines[at].key.faces().is_empty());
        for at in whole.into_iter().chain(single) {
            let (zone, name) = (lines[at].zone, name_of(at));
            let faces = pending.get(&(zone, name)).cloned().unwrap_or_default();
            let owners = names.owners(name, &faces);
            cards[at] = match owners.first() {
                Some(&card) if owners.len() == 1 => card,
                _ => *apart.entry(name).or_insert_with(|| numbers.next()),
            };
            for face in lines[at].key.faces() {
                let owners = pending.entry((zone, face)).or_default();
                owners.insert(cards[at]);
            }
        }
        for ((_, face), cards) in pending {
            names
                .pending
                .entry(face.to_owned())
                .or_default()
                .extend(cards);
        }
        Ok(Self { cards, names })
    }

    /// Os nomes de `line` que a carta perderia se a linha saísse do deck.
    pub(crate) fn shown_only(&self, line: &Named<'_>, card: usize) -> Vec<Shown> {
        let key = CardKey::new(line.name, None, None, None);
        let has_other = |owners: &Owners, name: &str| {
            let cards = owners.get(name);
            cards.is_some_and(|cards| cards.iter().any(|&other| other != card))
        };
        let others = |kind: usize, name: &str| {
            has_other(&self.names.all[kind], name)
                || kind == 1 && has_other(&self.names.pending, name)
        };
        let mut found = Vec::new();
        for (kind, names) in [key.names(), key.faces()].into_iter().enumerate() {
            for name in names {
                // O nome que ninguém procura não está em `all`.
                if !owns(&self.names.all[kind], name, card) {
                    continue;
                }
                // Exibido, o nome inteiro ganha da face de outra carta.
                let wins = kind == 0 && !others(0, name) && others(1, name);
                if wins || !owns(&self.names.stored[kind], name, card) {
                    found.push(Shown {
                        is_alone: !others(0, name) && !others(1, name),
                        name: name.clone(),
                        is_face: kind == 1,
                    });
                }
            }
        }
        found
    }
}

/// Dá números que ainda não são de nenhuma carta.
struct Numbers(usize);

impl Numbers {
    fn next(&mut self) -> usize {
        self.0 += 1;
        self.0
    }
}

/// O `oracle_id` das cartas que têm o nome, em qualquer impressão guardada.
pub(crate) fn stored(conn: &Connection, name: &str, is_face: bool) -> Outcome<Vec<String>> {
    conn.prepare_cached(
        "SELECT DISTINCT p.oracle_id FROM printing_names n
         JOIN printings p ON p.id = n.printing_id
         WHERE n.name = ?1 AND n.is_face = ?2",
    )
    .and_then(|mut select| {
        let rows = select.query_map((name, is_face), |row| row.get(0))?;
        rows.collect()
    })
    .map_err(failed)
}
