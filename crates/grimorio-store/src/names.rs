//! De que carta é cada linha de uma importação (ADR 0007).
//!
//! A linha com edição sabe a carta dela. A que só tem nome é da única carta que o
//! aparelho conhece com aquele nome, em todas as impressões guardadas, nas linhas
//! do deck e da lista e no que o deck aprendeu. Com mais de uma, fica à parte.
//!
//! Conhecer mais impressões pode levar uma linha a ficar à parte ou a achar a
//! carta que não achava, mas nunca de uma carta para outra: por isso o nome
//! inteiro só passa na frente da face quando uma linha do deck ou da lista o
//! exibe.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::decks::{CardKey, DeckCard, DeckId, Printing, group_cards};
use rusqlite::Connection;

use crate::lines::{NOW, UUID};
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
    fn shown(&self) -> CardKey {
        shown_key(self.name, self.printing)
    }
}

fn shown_key(name: &str, printing: Option<&Printing>) -> CardKey {
    let mut key = CardKey::new(name, None, None, None);
    if let Some(printing) = printing {
        key.add_name(&printing.name);
    }
    key
}

/// As cartas de cada nome, pelo número delas.
type Owners = BTreeMap<String, BTreeSet<usize>>;

/// O que se sabe dos nomes que aparecem sem edição.
#[derive(Default)]
struct Names {
    /// Nas impressões guardadas e nas linhas, de agora e de antes, inteiros e faces.
    all: [Owners; 2],
    /// Inteiros, exibidos numa linha com edição, ou o inglês dela.
    shown: Owners,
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

/// A carta de cada linha de `lines`, em números que só servem para comparar. Anota
/// no deck o que as linhas ensinam, para a próxima importação nele achar as mesmas cartas mesmo
/// que elas saiam do deck.
pub(crate) fn find_cards(
    conn: &Connection,
    deck: &DeckId,
    lines: &[Named<'_>],
) -> Outcome<Vec<usize>> {
    let (known, loose): (Vec<usize>, Vec<usize>) =
        (0..lines.len()).partition(|&at| lines[at].key.is_known());
    // A linha que só tem nome tem um nome só.
    let name_of = |at: usize| lines[at].key.names().first().map_or("", String::as_str);
    let wanted: BTreeSet<_> = loose.iter().map(|&at| name_of(at)).collect();
    for &at in &known {
        if let Some(oracle) = lines[at].key.oracle_id() {
            let is_wanted = |name: &&String| wanted.contains(name.as_str());
            let shown = lines[at].shown();
            let mut has_whole = false;
            for name in shown.names().iter().filter(is_wanted) {
                learn(conn, deck, name, false, oracle)?;
                has_whole = true;
            }
            // Com o nome inteiro vão as faces: a pendente que o tem é dona delas.
            for face in lines[at].key.faces() {
                if has_whole || is_wanted(&face) {
                    learn(conn, deck, face, true, oracle)?;
                }
            }
        }
    }

    let keys: Vec<_> = known.iter().map(|&at| lines[at].key.clone()).collect();
    let mut cards = vec![0; lines.len()];
    let mut oracles = BTreeMap::new();
    for ((&at, card), key) in known.iter().zip(group_cards(&keys)).zip(&keys) {
        cards[at] = card;
        if let Some(oracle) = key.oracle_id() {
            oracles.insert(oracle.to_owned(), card);
        }
    }
    let mut numbers = Numbers(lines.len());
    let mut names = Names::default();
    let mut number = |oracle| *oracles.entry(oracle).or_insert_with(|| numbers.next());
    for &name in &wanted {
        let shown = learned(conn, deck, name, false)?;
        if !shown.is_empty() {
            let shown = shown.iter().cloned().map(&mut number).collect();
            names.shown.insert(name.to_owned(), shown);
        }
        for kind in [0, 1] {
            let mut found = stored(conn, name, kind == 1)?;
            found.extend(learned(conn, deck, name, kind == 1)?);
            if !found.is_empty() {
                let found = found.into_iter().map(&mut number).collect();
                names.all[kind].insert(name.to_owned(), found);
            }
        }
    }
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
    Ok(cards)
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

/// O `oracle_id` das cartas que alguma linha do deck já exibiu com o nome.
fn learned(conn: &Connection, deck: &DeckId, name: &str, is_face: bool) -> Outcome<Vec<String>> {
    conn.prepare_cached(
        "SELECT oracle_id FROM deck_names
         WHERE deck_id = ?1 AND name = ?2 AND is_face = ?3 AND deleted_at IS NULL",
    )
    .and_then(|mut select| {
        let rows = select.query_map((&deck.0, name, is_face), |row| row.get(0))?;
        rows.collect()
    })
    .map_err(failed)
}

fn learn(conn: &Connection, deck: &DeckId, name: &str, is_face: bool, oracle: &str) -> Outcome<()> {
    conn.prepare_cached(&format!(
        "INSERT INTO deck_names (id, deck_id, name, is_face, oracle_id)
         VALUES ({UUID}, ?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING"
    ))
    .and_then(|mut insert| insert.execute((&deck.0, name, is_face, oracle)))
    .map_err(failed)?;
    Ok(())
}

/// O deck não tem mais a carta, ou o usuário disse que a linha era de outra: o que
/// ele aprendeu dela não vale mais.
pub(crate) fn forget(conn: &Connection, deck: &DeckId, oracle: &str) -> Outcome<()> {
    conn.prepare_cached(&format!(
        "UPDATE deck_names SET deleted_at = {NOW}
         WHERE deck_id = ?1 AND oracle_id = ?2 AND deleted_at IS NULL"
    ))
    .and_then(|mut update| update.execute([&deck.0, oracle]))
    .map_err(failed)?;
    Ok(())
}

/// O usuário corrigiu o nome de uma linha da carta: o que nenhuma linha dela em `cards`,
/// as do deck, ainda exibe não vale mais.
pub(crate) fn forget_name(
    conn: &Connection,
    deck: &DeckId,
    oracle: &str,
    name: &str,
    cards: &[DeckCard],
) -> Outcome<()> {
    let old = CardKey::new(name, None, None, None);
    let (mut names, mut faces) = (BTreeSet::new(), BTreeSet::new());
    for card in cards {
        if card.oracle_id.as_deref() == Some(oracle) {
            let printing = card.printing.as_ref();
            names.extend(shown_key(&card.name, printing).names().iter().cloned());
            let whole = CardKey::new(&card.name, None, None, printing);
            faces.extend(whole.faces().iter().cloned());
        }
    }
    let gone = |all: &[String], kept: &BTreeSet<String>| -> Vec<String> {
        let gone = all.iter().filter(|name| !kept.contains(*name));
        gone.cloned().collect()
    };
    for (is_face, gone) in [
        (false, gone(old.names(), &names)),
        (true, gone(old.faces(), &faces)),
    ] {
        for name in gone {
            conn.prepare_cached(&format!(
                "UPDATE deck_names SET deleted_at = {NOW}
                 WHERE deck_id = ?1 AND oracle_id = ?2 AND name = ?3 AND is_face = ?4
                   AND deleted_at IS NULL"
            ))
            .and_then(|mut update| update.execute((&deck.0, oracle, name, is_face)))
            .map_err(failed)?;
        }
    }
    Ok(())
}
