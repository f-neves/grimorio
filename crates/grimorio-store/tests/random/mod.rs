//! Gravações sorteadas, com semente fixa, conferidas contra um modelo simples:
//! um mapa de linhas e, na importação, as regras do ADR 0007 escritas à parte.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::deck_limit::{CopyRule, fit_list};
use grimorio_core::decks::{
    CardsWritten, DeckCard, DeckCardId, DeckId, LeftOut, NewDeckCard, NewLine, NewPrinting,
    Printing, PrintingChange, add_line, add_lines, edit_lines, group_cards, line_key, over_limit,
};
use grimorio_core::text::normalize_name;
use grimorio_store::Store;
use rusqlite::Connection;

use crate::common::{card, pending, printing};

// Poucas cartas e zonas, para as linhas se encontrarem mais.
const ZONES: [CardZone; 2] = [CardZone::Main, CardZone::Side];

/// Nome em inglês e os impressos em `pt` e `es`. As duas primeiras têm o mesmo
/// nome impresso em `pt`, e as duas últimas, uma face em comum em cada idioma.
const CARDS: [(&str, [&str; 2]); 4] = [
    ("Negate", ["Negar", "Negación"]),
    ("Cancel", ["Negar", "Anular"]),
    ("Fire", ["Fogo", "Fuego"]),
    ("Fire // Ice", ["Fogo // Gelo", "Fuego // Hielo"]),
];

/// Nomes sem edição. O de `Zelo` só aparece aqui: nenhuma impressão o tem, e uma
/// das faces é o nome impresso de outra carta.
const LOOSE: [&str; 13] = [
    "Negate",
    "Negar",
    "NEGAR",
    "Negación",
    "Anular",
    "Fire",
    "Gelo",
    "Fuego",
    "Fire // Ice",
    "Fogo",
    "Fogo // Gelo",
    "Zelo",
    "Fogo // Zelo",
];

/// Zona, impressão ou nome, acabamento e proxy.
type Key = (&'static str, String, &'static str, bool);
type Model = BTreeMap<Key, u64>;

/// O sorteio, com os nomes que as impressões já deram a cada `oracle_id`, e os que
/// as linhas do deck ou da lista deram nas importações: nome, se é face, e carta.
///
/// O terceiro é do deck da vez: cada um tem o seu.
struct Dice(
    u64,
    BTreeSet<(String, String)>,
    BTreeSet<(String, bool, String)>,
);

impl Dice {
    /// De 0 até antes de `sides`.
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }

    fn one_in(&mut self, sides: u64) -> bool {
        self.roll(sides) == 0
    }

    fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        let sides = u64::try_from(from.len()).unwrap();
        from[usize::try_from(self.roll(sides)).unwrap()]
    }

    fn finish(&mut self) -> CardFinish {
        self.pick(&[
            CardFinish::Nonfoil,
            CardFinish::Nonfoil,
            CardFinish::Foil,
            CardFinish::Etched,
        ])
    }

    /// As edições `pt` e `es` trazem o nome impresso; `x` é de quem só guardou o nome
    /// exibido, sem dizer que ele é o impresso.
    fn identified(&mut self) -> NewDeckCard {
        let (name, others) = self.pick(&CARDS);
        self.edition(name, others)
    }

    fn edition(&mut self, name: &str, others: [&'static str; 2]) -> NewDeckCard {
        let edition = self.pick(&["a", "b", "pt", "es", "x"]);
        let mut new = card(printing(name, edition));
        let other = match edition {
            "pt" => others[0],
            "es" => others[1],
            _ => self.pick(&others),
        };
        let oracle = new.printing.as_ref().unwrap().printing().oracle_id.clone();
        self.1.insert((oracle, name.to_owned()));
        let is_printed = edition == "pt" || edition == "es";
        if is_printed {
            let printing = Printing {
                printed_name: Some(other.to_owned()),
                ..printing(name, edition)
            };
            self.1
                .insert((printing.oracle_id.clone(), other.to_owned()));
            new = card(printing);
        }
        if edition == "x" || is_printed && self.one_in(2) {
            other.clone_into(&mut new.name);
        }
        new
    }

    fn card(&mut self, loose: bool, proxy: bool) -> NewDeckCard {
        let mut new = if loose && self.one_in(3) {
            pending(self.pick(&LOOSE))
        } else {
            let mut new = self.identified();
            if loose && self.one_in(2) {
                let printing = new.printing.map(NewPrinting::into_printing);
                new.printing = printing.map(NewPrinting::Suggested);
            }
            new
        };
        new.zone = self.pick(&ZONES);
        new.finish = self.finish();
        new.proxy = proxy && self.one_in(3);
        new.quantity = u32::try_from(1 + self.roll(4)).unwrap();
        new
    }
}

/// Uma linha, do deck ou da lista, como o modelo a vê.
#[derive(Debug, Clone)]
struct Row {
    key: Key,
    quantity: u64,
    /// Vazia também na que só é sugerida.
    printing: Option<String>,
    /// A edição sugerida.
    suggested: Option<String>,
    oracle: Option<String>,
    names: Vec<String>,
    faces: Vec<String>,
}

impl Row {
    fn new(
        (zone, finish, proxy, quantity): (CardZone, CardFinish, bool, u32),
        name: &str,
        printing: Option<&Printing>,
    ) -> Self {
        let line = match printing {
            Some(printing) => printing.id.clone(),
            None => format!("nome:{}", normalize_name(name)),
        };
        let printed = printing.and_then(|p| p.printed_name.as_deref());
        let whole = [Some(name), printing.map(|p| &*p.name), printed];
        let whole = || whole.into_iter().flatten();
        let split = whole().filter(|name| name.contains(" // "));
        let faces = split.flat_map(|name| name.split(" // "));
        Self {
            key: (zone.code(), line, finish.code(), proxy),
            quantity: quantity.into(),
            printing: printing.map(|p| p.id.clone()),
            suggested: None,
            oracle: printing.map(|p| p.oracle_id.clone()),
            names: whole().map(normalize_name).collect(),
            faces: faces.map(normalize_name).collect(),
        }
    }

    fn of(card: &DeckCard) -> Self {
        let line = (card.zone, card.finish, card.proxy, card.quantity);
        let mut row = Self::new(line, &card.name, card.printing.as_ref());
        // A linha pode ter a impressão sem os dados dela.
        if let Some(printing) = &card.printing_id {
            row.key.1.clone_from(printing);
        }
        Self {
            oracle: card.oracle_id.clone(),
            printing: card.printing_id.clone(),
            ..row
        }
    }

    fn asked(card: &NewDeckCard) -> Self {
        let line = (card.zone, card.finish, card.proxy, card.quantity);
        let printing = card.printing.as_ref();
        let row = Self::new(line, &card.name, printing.map(NewPrinting::printing));
        match printing.and_then(NewPrinting::suggestion) {
            // A chave continua a da impressão: diz de que carta ela é.
            Some(suggested) => Self {
                printing: None,
                suggested: Some(suggested.id.clone()),
                ..row
            },
            None => row,
        }
    }
}

fn faces(name: &str) -> impl Iterator<Item = &str> {
    name.split(" // ").filter(move |face| *face != name)
}

/// As cartas de um nome: nas linhas, nas impressões já vistas e, entre as
/// pendentes da zona, as que o têm como face.
struct Owners {
    whole: BTreeSet<String>,
    faces: BTreeSet<String>,
    /// Uma linha com edição exibe o nome, ou é o inglês dela.
    is_shown: bool,
}

fn owners(name: &str, zone: &str, all: &[&Row], dice: &Dice) -> Owners {
    let known = || {
        all.iter()
            .filter_map(|row| Some((row, row.oracle.clone()?)))
    };
    let mut whole: BTreeSet<_> = known()
        .filter(|(row, _)| row.names.iter().any(|other| other == name))
        .map(|(_, oracle)| oracle)
        .collect();
    let mut faced: BTreeSet<_> = known()
        .filter(|(row, _)| row.faces.iter().any(|face| face == name))
        .map(|(_, oracle)| oracle)
        .collect();
    for (oracle, stored) in &dice.1 {
        let stored = normalize_name(stored);
        if stored == name {
            whole.insert(oracle.clone());
        }
        if faces(&stored).any(|face| face == name) {
            faced.insert(oracle.clone());
        }
    }
    let mut was_shown = false;
    for (_, is_face, oracle) in dice.2.iter().filter(|(other, ..)| other == name) {
        was_shown |= !is_face;
        let to = if *is_face { &mut faced } else { &mut whole };
        to.insert(oracle.clone());
    }
    let pending = all
        .iter()
        .filter(|row| row.oracle.is_none() && row.key.0 == zone);
    let pending = pending.filter(|row| row.faces.iter().any(|face| face == name));
    faced.extend(pending.map(|row| card_of(row, all, dice)));
    Owners {
        whole,
        faces: faced,
        is_shown: was_shown
            || known().any(|(row, _)| row.names[..2].iter().any(|other| other == name)),
    }
}

/// A carta de cada linha: o `oracle_id`, ou o nome da que não se sabe qual é.
fn card_of(row: &Row, all: &[&Row], dice: &Dice) -> String {
    if let Some(oracle) = &row.oracle {
        return oracle.clone();
    }
    let name = &row.names[0];
    let found = owners(name, row.key.0, all, dice);
    let mut cards = found.whole;
    if !found.is_shown {
        cards.extend(found.faces);
    }
    let only = cards.first().filter(|_| cards.len() == 1);
    only.cloned().unwrap_or_else(|| format!("nome:{name}"))
}

fn model(rows: &[Row]) -> Model {
    let mut model = Model::new();
    for row in rows {
        *model.entry(row.key.clone()).or_default() += row.quantity;
    }
    model
}

fn rows(store: &Store, deck: &DeckId) -> Vec<Row> {
    let cards = store.read_deck(deck).unwrap().cards;
    cards.iter().map(Row::of).collect()
}

fn count(model: &Model, proxy: bool) -> u64 {
    let same = model.iter().filter(|(key, _)| key.3 == proxy);
    same.map(|(_, quantity)| quantity).sum()
}

/// Confere uma importação, carta por carta. Devolve o que estiver errado.
fn check_import(
    before: &[Row],
    list: &[Row],
    after: &Model,
    dice: &Dice,
) -> Result<(), &'static str> {
    let all: Vec<&Row> = before.iter().chain(list).collect();
    // Nenhuma linha nova tem impressão ou nome que não estivesse antes.
    let cards: BTreeMap<_, _> = all
        .iter()
        .map(|row| ((row.key.0, &row.key.1), card_of(row, &all, dice)))
        .collect();
    let mut cited = BTreeMap::<_, (Vec<Row>, Vec<Row>, Model)>::new();
    for (key, quantity) in after {
        let card = (key.0, &cards[&(key.0, &key.1)]);
        let now = &mut cited.entry(card).or_default().2;
        now.insert(key.clone(), *quantity);
    }
    for row in list {
        let card = (row.key.0, &cards[&(row.key.0, &row.key.1)]);
        cited.entry(card).or_default().0.push(row.clone());
    }
    for row in before {
        let card = (row.key.0, &cards[&(row.key.0, &row.key.1)]);
        cited.entry(card).or_default().1.push(row.clone());
    }
    for (asked, old, now) in cited.into_values() {
        let owned = model(&old);
        if asked.is_empty() {
            if now != owned {
                return Err("mudou carta que a lista não cita");
            }
            continue;
        }
        let wanted = model(&asked);
        let total: u64 = wanted.values().sum();
        if count(&now, false) + count(&now, true) != total {
            return Err("o total não é o da lista");
        }
        let identified = asked.iter().all(|row| row.printing.is_some());
        if asked.iter().any(|row| row.key.3) {
            if identified && now != wanted {
                return Err("a lista marca proxy, e as linhas não são as dela");
            }
            continue;
        }
        let room = total.saturating_sub(count(&owned, false));
        if count(&now, true) != room.min(count(&owned, true)) {
            return Err("número de proxies");
        }
        let is_listed = |(key, quantity): (&Key, &u64)| {
            key.3 || wanted.get(key).is_some_and(|most| quantity <= most)
        };
        // Só a proxy sem edição pode ganhar uma.
        let more = |from: &Model, than: &Model, pending: bool| -> u64 {
            let proxies = from.iter().filter(|(key, _)| key.3);
            let some = proxies.filter(|(key, _)| key.1.starts_with("nome:") == pending);
            some.map(|(key, quantity)| quantity.saturating_sub(than.get(key).copied().unwrap_or(0)))
                .sum()
        };
        if more(&now, &owned, true) > 0 || more(&now, &owned, false) > more(&owned, &now, true) {
            return Err("uma proxy cresceu ou mudou de edição");
        }
        if identified && !now.iter().all(is_listed) {
            return Err("cópia real fora das edições da lista");
        }
        // Lista sem edição não troca o que o deck tem: só corta do fim.
        if asked
            .iter()
            .all(|row| row.printing.is_none() && row.key.2 == "nonfoil")
        {
            let mut left = total;
            let mut missing = 0;
            for row in old.iter().filter(|row| !row.key.3) {
                let stays = left.min(row.quantity);
                left -= stays;
                let has = now.get(&row.key).copied().unwrap_or(0);
                // A que só tem nome pode ganhar edição.
                if row.printing.is_some() {
                    missing += stays.saturating_sub(has);
                }
            }
            if missing > 0 {
                return Err("a lista sem edição trocou uma linha");
            }
            // Com sugestão em todas, a cópia que falta não vai para outra edição.
            let suggested: Option<BTreeSet<_>> =
                asked.iter().map(|row| row.suggested.as_ref()).collect();
            let grew = |(key, quantity): (&Key, &u64)| {
                !key.3 && *quantity > owned.get(key).copied().unwrap_or(0)
            };
            // A que só tinha nome também pode ir para a edição de outra linha do deck.
            let named = old.iter().any(|row| row.printing.is_none());
            let had =
                |id: &String| named && old.iter().any(|row| row.printing.as_ref() == Some(id));
            let is_out = |all: BTreeSet<&String>| {
                let mut grown = now.iter().filter(|line| grew(*line));
                grown.any(|(key, _)| !all.contains(&key.1) && !had(&key.1))
            };
            if suggested.is_some_and(is_out) {
                return Err("cópia nova fora da edição sugerida");
            }
        }
    }
    Ok(())
}

/// Anota os nomes sem edição que as linhas conhecidas têm.
fn learn(dice: &mut Dice, rows: &[Row]) {
    let loose = rows.iter().filter(|row| row.oracle.is_none());
    let loose: BTreeSet<_> = loose.map(|row| &row.names[0]).collect();
    for row in rows {
        let Some(oracle) = &row.oracle else { continue };
        let whole = row.names[..2].iter().filter(|name| loose.contains(name));
        let whole: Vec<_> = whole.collect();
        let is_known = |face: &&String| !whole.is_empty() || loose.contains(face);
        for face in row.faces.iter().filter(is_known) {
            dice.2.insert((face.clone(), true, oracle.clone()));
        }
        for name in whole {
            dice.2.insert((name.clone(), false, oracle.clone()));
        }
    }
}

/// Faz uma gravação sorteada no banco e no modelo.
fn write(dice: &mut Dice, store: &mut Store, deck: &DeckId, lines: &mut Model) -> CardsWritten {
    let cards = store.read_deck(deck).unwrap().cards;
    let mut previewed = cards.clone();
    let picked: Vec<DeckCard> = cards.into_iter().filter(|_| dice.one_in(3)).collect();
    let mut ids: Vec<DeckCardId> = picked.iter().map(|card| card.id.clone()).collect();
    // Um id repetido conta uma vez só.
    ids.extend(ids.first().cloned());
    let kind = dice.roll(7);
    if (2..6).contains(&kind) {
        for card in &picked {
            lines.remove(&Row::of(card).key);
        }
    }
    let mut enter = |key: Key, quantity: u32| *lines.entry(key).or_default() += u64::from(quantity);
    match kind {
        0 | 1 => {
            let new = dice.card(true, true);
            *lines = added(&previewed, &new);
            assert!(preview(CopyRule::Ignored, &mut previewed, &new));
            let written = store.add_card(deck, &new);
            assert_added(store, deck, &previewed);
            written
        }
        2 => {
            let zone = dice.pick(&ZONES);
            for card in &picked {
                let key = Row::of(card).key;
                enter((zone.code(), key.1, key.2, key.3), card.quantity);
            }
            edit(&mut previewed, &ids, |card| card.zone = zone);
            let written = store.move_cards(&ids, zone);
            assert_previewed(store, deck, &previewed);
            written
        }
        3 => {
            let proxy = dice.one_in(2);
            for card in &picked {
                let key = Row::of(card).key;
                enter((key.0, key.1, key.2, proxy), card.quantity);
            }
            edit(&mut previewed, &ids, |card| card.proxy = proxy);
            let written = store.set_cards_proxy(&ids, proxy);
            assert_previewed(store, deck, &previewed);
            written
        }
        4 => {
            let mut changes = Vec::new();
            for card in &picked {
                let shown = normalize_name(&card.name);
                let same = CARDS.iter().find(|(name, others)| match &card.oracle_id {
                    Some(oracle) => *oracle == format!("oracle-{name}"),
                    None => {
                        normalize_name(&format!("{name} {}", others.join(" "))).contains(&shown)
                    }
                });
                // `Zelo` não é de nenhuma: vira a de duas faces.
                let (name, others) = same.unwrap_or(&CARDS[3]);
                // Às vezes o usuário diz que a linha é de outra carta.
                let (name, others) = if dice.one_in(4) {
                    dice.pick(&CARDS)
                } else {
                    (*name, *others)
                };
                let oracle = format!("oracle-{name}");
                if let Some(old) = card.oracle_id.as_ref().filter(|old| **old != oracle) {
                    dice.2.retain(|(_, _, of)| of != old);
                }
                let printing = dice.edition(name, others).printing.unwrap();
                let printing = printing.into_printing();
                let finish = dice.one_in(2).then(|| dice.finish());
                let code = finish.unwrap_or(card.finish).code();
                let key = (card.zone.code(), printing.id.clone(), code, card.proxy);
                enter(key, card.quantity);
                changes.push(PrintingChange {
                    card: card.id.clone(),
                    printing,
                    name: None,
                    finish,
                });
            }
            store.set_card_printings(&changes)
        }
        5 => store.remove_cards(&ids),
        _ => {
            let Some(card) = picked.first() else {
                return CardsWritten::default();
            };
            let quantity = u32::try_from(dice.roll(4)).unwrap();
            let key = Row::of(card).key;
            if quantity == 0 {
                lines.remove(&key);
            } else {
                lines.insert(key, quantity.into());
            }
            store.set_card_quantity(&card.id, quantity)
        }
    }
    .unwrap()
}

/// A mudança num deck sem limite.
fn edit(cards: &mut Vec<DeckCard>, ids: &[DeckCardId], change: impl Fn(&mut DeckCard)) {
    let left_out = edit_lines(CopyRule::Ignored, cards, ids, change, || {
        DeckCardId(String::new())
    });
    assert_eq!(left_out, []);
}

/// O deck depois de somar uma carta, pela regra escrita à parte.
fn added(before: &[DeckCard], new: &NewDeckCard) -> Model {
    let printing = new.printing.as_ref().map(NewPrinting::printing);
    let new = Row::asked(new);
    let of_printing = |id: &String| {
        let known = before.iter().filter(|card| card.oracle_id.is_some());
        let mut same = known.filter(|card| card.printing_id.as_ref() == Some(id));
        same.find_map(|card| card.oracle_id.clone())
    };
    let before: Vec<Row> = before
        .iter()
        .map(|card| {
            let mut card = card.clone();
            // A impressão que chega completa a linha que não tinha os dados.
            if let Some(printing) = printing.filter(|p| Some(&p.id) == card.printing_id.as_ref()) {
                card.oracle_id = Some(printing.oracle_id.clone());
                card.printing = Some(printing.clone());
            }
            // E a que outra linha da mesma impressão já tem diz de que carta esta é.
            if card.oracle_id.is_none() {
                card.oracle_id = card.printing_id.as_ref().and_then(of_printing);
            }
            Row::of(&card)
        })
        .collect();
    let mut lines = model(&before);
    let mut key = new.key.clone();
    if new.suggested.is_some() {
        // De que carta é a linha, só pelo que o deck e a carta nova mostram.
        let known = || {
            before
                .iter()
                .chain([&new])
                .filter(|row| row.oracle.is_some())
        };
        let is_same = |row: &&Row| {
            if row.oracle.is_some() {
                return row.oracle == new.oracle;
            }
            // As sem carta de mesma impressão ou de mesmo nome são uma só, com todos os nomes.
            let mut names: BTreeSet<_> = row.names.iter().collect();
            let mut printings: BTreeSet<_> = row.printing.iter().collect();
            for _ in &before {
                for other in before.iter().filter(|other| other.oracle.is_none()) {
                    if other.names.iter().any(|name| names.contains(name))
                        || other.printing.iter().any(|id| printings.contains(id))
                    {
                        names.extend(&other.names);
                        printings.extend(&other.printing);
                    }
                }
            }
            let having = |all: fn(&Row) -> &[String]| -> BTreeSet<_> {
                let has = |other: &&Row| all(other).iter().any(|name| names.contains(name));
                known().filter(has).map(|other| &other.oracle).collect()
            };
            let mut owners = having(|row| &row.names);
            if owners.is_empty() {
                owners = having(|row| &row.faces);
            }
            owners == BTreeSet::from([&new.oracle])
        };
        let zone = before.iter().filter(|row| row.key.0 == key.0);
        let same: Vec<_> = zone.filter(is_same).collect();
        let near = same
            .iter()
            .filter(|row| (row.key.2, row.key.3) == (key.2, key.3));
        let most = near.clone().map(|row| row.quantity).max();
        if let Some(twin) = near.clone().find(|row| Some(row.quantity) == most) {
            if same.iter().all(|row| row.printing.is_none()) {
                lines.remove(&twin.key);
                lines.insert(key.clone(), twin.quantity);
            } else {
                key = twin.key.clone();
            }
        }
    }
    *lines.entry(key).or_default() += new.quantity;
    lines
}

/// Soma a carta nas linhas que a tela mostra. Diz se coube.
fn preview(rule: CopyRule<'_>, cards: &mut Vec<DeckCard>, new: &NewDeckCard) -> bool {
    let line = NewLine {
        id: DeckCardId(String::new()),
        deck_id: DeckId(String::new()),
        added_at: 0,
    };
    add_line(rule, cards, new, line).is_some()
}

/// O deck ficou como a tela mostrou. O id e a hora das novas são do banco.
fn assert_added(store: &Store, deck: &DeckId, previewed: &[DeckCard]) {
    let saved = store.read_deck(deck).unwrap().cards;
    let previewed: Vec<_> = previewed
        .iter()
        .zip(&saved)
        .map(|(card, saved)| {
            let mut card = card.clone();
            if card.id.0.is_empty() {
                card.id = saved.id.clone();
                card.deck_id = saved.deck_id.clone();
                card.added_at = saved.added_at;
            }
            card
        })
        .chain(previewed.iter().skip(saved.len()).cloned())
        .collect();
    assert_eq!(previewed, saved);
}

/// A tela mostra a mudança antes de o banco responder, com a mesma regra dele.
fn assert_previewed(store: &Store, deck: &DeckId, previewed: &[DeckCard]) {
    let sorted = |cards: &[DeckCard]| {
        let mut cards = cards.to_vec();
        cards.sort_by(|one, other| one.id.cmp(&other.id));
        cards
    };
    let saved = store.read_deck(deck).unwrap().cards;
    assert_eq!(sorted(previewed), sorted(&saved));
}

/// Importa uma lista sorteada duas vezes: a segunda não muda nada.
fn import(dice: &mut Dice, store: &mut Store, deck: &DeckId) -> CardsWritten {
    let (loose, proxy) = (dice.one_in(2), dice.one_in(3));
    let size = 1 + dice.roll(6);
    let list: Vec<_> = (0..size).map(|_| dice.card(loose, proxy)).collect();
    let asked: Vec<_> = list.iter().map(Row::asked).collect();
    let before = rows(store, deck);
    let written = store.replace_cards(deck, &list).unwrap();
    let after = model(&rows(store, deck));
    let case = || {
        let list = asked
            .iter()
            .map(|row| (&row.names[0], &row.key, row.quantity));
        let list: Vec<_> = list.collect();
        let before = before
            .iter()
            .map(|row| (&row.names[0], &row.key, row.quantity));
        let before: Vec<_> = before.collect();
        format!("deck {before:?}\nlista {list:?}\nficou {after:?}")
    };
    if let Err(error) = check_import(&before, &asked, &after, dice) {
        assert_eq!(error, "", "{}", case());
    }
    let again = store.replace_cards(deck, &list).unwrap();
    assert_eq!(again, CardsWritten::default(), "de novo: {}", case());
    learn(dice, &[before, asked].concat());
    written
}

pub(crate) fn run() {
    for seed in 1..=40 {
        let mut dice = Dice(
            0x9E37_79B9_7F4A_7C15 ^ seed,
            BTreeSet::new(),
            BTreeSet::new(),
        );
        let mut store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let decks = ["Um", "Dois"].map(|name| {
            let deck = store.create_deck(name, None).unwrap().id;
            for _ in 0..3 {
                store.add_card(&deck, &dice.card(true, true)).unwrap();
            }
            deck
        });
        let mut learned = [BTreeSet::new(), BTreeSet::new()];
        // O que uma tela teria, só com o que cada gravação devolve.
        let mut screens = decks.each_ref().map(|deck| {
            let cards = store.read_deck(deck).unwrap().cards.into_iter();
            cards.map(|c| (c.id.clone(), c)).collect::<BTreeMap<_, _>>()
        });
        for step in 0..60 {
            let at = usize::from(dice.one_in(3));
            let (deck, other) = (&decks[at], &decks[1 - at]);
            std::mem::swap(&mut dice.2, &mut learned[at]);
            let untouched = model(&rows(&store, other));
            let before = rows(&store, deck);
            let mut lines = model(&before);
            let written = if dice.one_in(2) {
                let written = import(&mut dice, &mut store, deck);
                lines = model(&rows(&store, deck));
                written
            } else {
                write(&mut dice, &mut store, deck, &mut lines)
            };
            let summary = store.read_deck(deck).unwrap();
            let after: Vec<_> = summary.cards.iter().map(Row::of).collect();
            let found = model(&after);
            assert_eq!(found, lines, "semente {seed}, passo {step}");
            assert_eq!(found.len(), summary.cards.len(), "linha repetida");
            assert_eq!(summary.summary.card_count, lines.values().sum::<u64>());
            // A carta que saiu do deck leva os nomes que ele aprendeu dela.
            for row in &before {
                if after.iter().all(|now| now.oracle != row.oracle) {
                    dice.2.retain(|(_, _, of)| Some(of) != row.oracle.as_ref());
                }
            }
            // Mudou alguma linha, então vem o resumo do deck, já certo.
            let wrote = !(written.changed.is_empty() && written.removed.is_empty());
            let decks: &[_] = if wrote {
                std::slice::from_ref(&summary.summary)
            } else {
                &[]
            };
            assert_eq!(written.decks, decks, "semente {seed}, passo {step}");
            let screen = &mut screens[at];
            for id in &written.removed {
                screen.remove(id);
            }
            screen.extend(written.changed.into_iter().map(|c| (c.id.clone(), c)));
            let cards = summary.cards.into_iter().map(|c| (c.id.clone(), c));
            assert_eq!(*screen, cards.collect(), "semente {seed}, passo {step}");
            assert_eq!(model(&rows(&store, other)), untouched);
            std::mem::swap(&mut dice.2, &mut learned[at]);
        }
        // Toda junção leva, pelo caminho, a uma linha que não se juntou a outra.
        let lost: u32 = store
            .into_connection()
            .query_row(
                "WITH RECURSIVE path (start, id, steps) AS (
                   SELECT id, merged_into, 1 FROM deck_cards WHERE merged_into IS NOT NULL
                   UNION ALL
                   SELECT start, merged_into, steps + 1 FROM path JOIN deck_cards USING (id)
                   WHERE merged_into IS NOT NULL AND steps < 1000)
                 SELECT COUNT(*) FROM path WHERE steps = 1000",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(lost, 0);
    }
}

/// Somar uma lista de uma vez dá o mesmo que somar carta por carta.
pub(crate) fn add_lists() {
    let new = || Store::new(Connection::open_in_memory().unwrap()).unwrap();
    // Os ids e as datas são de cada banco.
    let shown = |card: &DeckCard| DeckCard {
        id: DeckCardId(String::new()),
        deck_id: DeckId(String::new()),
        added_at: 0,
        tags: Vec::new(),
        ..card.clone()
    };
    let (mut joined, mut left) = (0, 0);
    for seed in 1..=300 {
        let mut dice = Dice(seed * 7_919, BTreeSet::new(), BTreeSet::new());
        let (mut one, mut many) = (new(), new());
        // Num deck sem limite, contra a regra escrita à parte; com limite, uma contra a outra.
        let format = (seed % 2 == 0).then_some("modern");
        let deck = one.create_deck("Deck", format).unwrap().id;
        let other = many.create_deck("Deck", format).unwrap().id;
        for round in 0..4 {
            let at = format!("semente {seed}, lista {round}");
            let count = 1 + dice.roll(12);
            let mut list: Vec<NewDeckCard> = Vec::new();
            for _ in 0..count {
                // Uma em quatro repete outra da lista, com outra quantidade.
                let mut card = dice.card(true, true);
                if !list.is_empty() && dice.one_in(4) {
                    let at = dice.roll(u64::try_from(list.len()).unwrap());
                    let quantity = card.quantity;
                    card = list[usize::try_from(at).unwrap()].clone();
                    card.quantity = quantity;
                }
                list.push(card);
            }
            let mut previewed = one.read_deck(&deck).unwrap().cards;
            let before = previewed.clone();
            let written = one.add_cards(&deck, &list).unwrap();
            for new in &list {
                let has_entered = preview(CopyRule::Format(format), &mut previewed, new);
                assert!(has_entered || format.is_some(), "{at}");
            }
            assert_added(&one, &deck, &previewed);
            let mut touched = BTreeSet::new();
            for card in &list {
                let was = many.read_deck(&other).unwrap().cards;
                let expected = added(&was, card);
                let step = many.add_card(&other, card).unwrap();
                // As da carta que não coube vêm mesmo sem mudar.
                let changed = step.changed.into_iter().filter(|card| !was.contains(card));
                touched.extend(changed.map(|card| card.id));
                left += u32::from(!step.left_out.is_empty());
                if format.is_none() {
                    assert_eq!(model(&rows(&many, &other)), expected, "{at}");
                }
            }

            let (whole, steps) = (one.read_deck(&deck), many.read_deck(&other));
            let (whole, steps) = (whole.unwrap(), steps.unwrap());
            let cards = |cards: &[DeckCard]| cards.iter().map(shown).collect::<Vec<_>>();
            assert_eq!(cards(&whole.cards), cards(&steps.cards), "{at}");
            let summary = &steps.summary;
            let expected = grimorio_core::decks::DeckSummary {
                id: deck.clone(),
                ..summary.clone()
            };
            assert_eq!(whole.summary, expected, "{at}");
            if !written.changed.is_empty() {
                assert_eq!(written.decks, std::slice::from_ref(&whole.summary), "{at}");
            }

            // As mesmas linhas mudaram, cada uma dita uma vez e já como ficou.
            let ids: BTreeSet<_> = written.changed.iter().map(|card| &card.id).collect();
            assert_eq!(ids.len(), written.changed.len(), "{at}");
            let changed = written.changed.iter();
            let changed = changed.filter(|card| !before.contains(card));
            let ids: BTreeSet<_> = changed.map(|card| &card.id).collect();
            let places = |cards: &[DeckCard], is_in: &dyn Fn(&DeckCardId) -> bool| -> Vec<usize> {
                let all = cards.iter().enumerate();
                let some = all.filter(|(_, card)| is_in(&card.id));
                some.map(|(at, _)| at).collect()
            };
            assert_eq!(
                places(&whole.cards, &|id| ids.contains(id)),
                places(&steps.cards, &|id| touched.contains(id)),
                "{at}"
            );
            for card in &written.changed {
                assert!(whole.cards.contains(card), "{at}");
            }
            let warned = over_limit(format, &whole.cards, |card| ids.contains(&card.id));
            assert_eq!(written.over_limit, warned, "{at}");
            assert!(written.removed.is_empty(), "{at}");
            joined += u32::from(whole.cards.len() < before.len() + list.len());
            // Como as que vêm do backup: com a impressão, sem os dados nem a carta dela.
            if dice.one_in(2) {
                (one, many) = (as_from_backup(one), as_from_backup(many));
            }
        }
    }
    // Sem isto, o sorteio poderia nunca juntar linhas nem chegar ao limite.
    assert!(joined > 200 && left > 200, "{joined} {left}");
}

/// Quantas cópias de cada carta em cada zona.
fn in_zones(cards: &[DeckCard]) -> BTreeMap<(&'static str, String), u32> {
    let mut all = BTreeMap::new();
    for card in cards {
        let key = (card.zone.code(), card.oracle_id.clone().unwrap());
        *all.entry(key).or_default() += card.quantity;
    }
    all
}

/// O deck depois da lista, só com as contas de cada zona: a que a lista cita e em que algo coube fica
/// com o que coube, e as outras ficam como estavam.
fn imported(
    rule: CopyRule<'_>,
    cards: &mut Vec<DeckCard>,
    list: &[NewDeckCard],
    line: impl Fn() -> NewLine,
) -> Vec<LeftOut> {
    let asked: Vec<_> = list.iter().map(|card| card.line(line())).collect();
    let keys: Vec<_> = asked.iter().chain(&*cards).map(DeckCard::key).collect();
    let (quantities, left_out) = fit_list(rule, &asked, cards, &group_cards(&keys));
    let entered = asked.into_iter().zip(quantities);
    let entered = entered.map(|(card, quantity)| DeckCard { quantity, ..card });
    let entered: Vec<_> = entered.filter(|card| card.quantity > 0).collect();
    let place = |card: &DeckCard| (card.zone, card.oracle_id.clone());
    cards.retain(|card| entered.iter().all(|other| place(other) != place(card)));
    cards.extend(entered);
    left_out
}

/// As linhas em ordem. O id e a hora das novas são do banco.
fn as_shown(cards: &[DeckCard], known: &BTreeSet<&DeckCardId>) -> BTreeMap<String, DeckCard> {
    let cards = cards.iter().map(|card| {
        let mut card = card.clone();
        if !known.contains(&card.id) {
            card.id = DeckCardId(String::new());
            card.added_at = 0;
        }
        (line_key(&card), card)
    });
    cards.collect()
}

/// Um pedido que passa pelo limite.
enum Ask<'a> {
    Add(&'a [NewDeckCard]),
    Replace(&'a [NewDeckCard]),
    Move(&'a [DeckCardId], CardZone),
    Print(&'a [DeckCardId], &'a [PrintingChange]),
    Count(&'a DeckCardId, u32),
}

impl Ask<'_> {
    fn in_store(&self, store: &mut Store, deck: &DeckId) -> CardsWritten {
        let written = match self {
            Self::Add(list) => store.add_cards(deck, list),
            Self::Replace(list) => store.replace_cards(deck, list),
            Self::Move(ids, zone) => store.move_cards(ids, *zone),
            Self::Print(_, changes) => store.set_card_printings(changes),
            Self::Count(id, quantity) => store.set_card_quantity(id, *quantity),
        };
        written.unwrap()
    }

    /// O mesmo pedido, só com as contas do núcleo.
    fn in_core(
        &self,
        rule: CopyRule<'_>,
        deck: &DeckId,
        cards: &mut Vec<DeckCard>,
    ) -> Vec<LeftOut> {
        let new_id = || DeckCardId(String::new());
        let line = || NewLine {
            id: new_id(),
            deck_id: deck.clone(),
            added_at: 0,
        };
        match self {
            Self::Add(list) => {
                let new = list.iter().map(|card| (card, line()));
                add_lines(rule, cards, new).unwrap().left_out
            }
            Self::Replace(list) => imported(rule, cards, list, line),
            Self::Move(ids, zone) => edit_lines(rule, cards, ids, |card| card.zone = *zone, new_id),
            Self::Print(ids, changes) => {
                let change = |card: &mut DeckCard| {
                    let mut all = changes.iter();
                    let change = all.find(|change| change.card == card.id).unwrap();
                    card.name.clone_from(change.name.as_ref().unwrap());
                    card.oracle_id = Some(change.printing.oracle_id.clone());
                    card.printing_id = Some(change.printing.id.clone());
                    card.printing = Some(change.printing.clone());
                };
                edit_lines(rule, cards, ids, change, new_id)
            }
            Self::Count(id, quantity) => {
                let change = |card: &mut DeckCard| card.quantity = *quantity;
                edit_lines(rule, cards, std::slice::from_ref(id), change, new_id)
            }
        }
    }
}

/// Nenhuma gravação passa do limite, seja qual for a porta. Só cartas com edição: a que só tem nome
/// pode ser de duas, e passa a ser da outra quando uma sai do deck.
pub(crate) fn within_the_limit() {
    let mut left = [0; 5];
    for seed in 1..=60 {
        let mut dice = Dice(seed * 104_729, BTreeSet::new(), BTreeSet::new());
        let mut store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let format = ["modern", "commander"][usize::from(dice.one_in(2))];
        let deck = store.create_deck("Deck", Some(format)).unwrap().id;
        for step in 0..40 {
            let cards = store.read_deck(&deck).unwrap().cards;
            let mut list = Vec::new();
            for _ in 0..=dice.roll(5) {
                let mut card = dice.card(false, true);
                if dice.one_in(3) {
                    card.zone = CardZone::Maybe;
                }
                list.push(card);
            }
            let picked: Vec<_> = cards.iter().filter(|_| dice.one_in(2)).collect();
            let ids: Vec<_> = picked.iter().map(|card| card.id.clone()).collect();
            let door = usize::try_from(dice.roll(5)).unwrap();
            let change = |card: &&DeckCard| {
                let (name, others) = dice.pick(&CARDS);
                PrintingChange {
                    card: card.id.clone(),
                    printing: dice.edition(name, others).printing.unwrap().into_printing(),
                    name: Some(name.to_owned()),
                    finish: None,
                }
            };
            let changes: Vec<_> = picked.iter().map(change).collect();
            let zone = dice.pick(&[CardZone::Main, CardZone::Maybe]);
            let quantity = 1 + u32::try_from(dice.roll(6)).unwrap();
            let ask = match door {
                0 => Ask::Add(&list),
                1 => Ask::Replace(&list),
                2 => Ask::Move(&ids, zone),
                3 => Ask::Print(&ids, &changes),
                _ => match ids.first() {
                    Some(id) => Ask::Count(id, quantity),
                    None => continue,
                },
            };
            let mut shown = cards.clone();
            let expected = ask.in_core(CopyRule::Format(Some(format)), &deck, &mut shown);
            let written = ask.in_store(&mut store, &deck);
            left[door] += written.left_out.len();
            let now = store.read_deck(&deck).unwrap();
            let at = format!("semente {seed}, passo {step}, porta {door}");
            assert_eq!(written.left_out, expected, "{at}");
            if door == 1 {
                // A importação escolhe a edição e a linha: o núcleo diz quantas em cada zona.
                assert_eq!(in_zones(&now.cards), in_zones(&shown), "{at}");
            } else {
                let known: BTreeSet<_> = cards.iter().map(|card| &card.id).collect();
                assert_eq!(
                    as_shown(&now.cards, &known),
                    as_shown(&shown, &known),
                    "{at}"
                );
            }
            let over = over_limit(Some(format), &now.cards, |_| true);
            assert_eq!(over, [], "semente {seed}, passo {step}, porta {door}");
            assert!(
                written.left_out.iter().all(|out| out.left_out > 0),
                "semente {seed}, passo {step}"
            );
            // Pedir de novo a mesma lista não muda nada.
            if door == 1 {
                let again = store.replace_cards(&deck, &list).unwrap();
                assert_eq!(
                    again.left_out, written.left_out,
                    "semente {seed}, passo {step}"
                );
                let after = store.read_deck(&deck).unwrap();
                assert_eq!((again.removed.len(), &after), (0, &now), "{seed} {step}");
            }
        }
    }
    assert!(left.iter().all(|times| *times > 20), "{left:?}");
}

/// Tira de algumas linhas o que só o Scryfall diz.
fn as_from_backup(store: Store) -> Store {
    let conn = store.into_connection();
    conn.execute_batch(
        "UPDATE deck_cards SET oracle_id = NULL WHERE printing_id IS NOT NULL AND quantity % 2 = 0;
         DELETE FROM printings WHERE id IN (
           SELECT printing_id FROM deck_cards WHERE oracle_id IS NULL AND printing_id IS NOT NULL);",
    )
    .unwrap();
    Store::new(conn).unwrap()
}
