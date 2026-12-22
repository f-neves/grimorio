//! Gravações sorteadas, com semente fixa, conferidas contra um modelo simples:
//! um mapa de linhas e, na importação, as regras do ADR 0007 escritas à parte.

use std::collections::{BTreeMap, BTreeSet};

use grimorio_core::csv::CardFinish;
use grimorio_core::deck_import::CardZone;
use grimorio_core::decks::{
    CardsWritten, DeckCard, DeckCardId, DeckId, NewDeckCard, Printing, PrintingChange,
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

/// O sorteio, com os nomes que as impressões já deram a cada `oracle_id`.
struct Dice(u64, BTreeSet<(String, String)>);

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
        let oracle = new.printing.as_ref().unwrap().oracle_id.clone();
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
            self.identified()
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
    printing: Option<String>,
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
            oracle: printing.map(|p| p.oracle_id.clone()),
            names: whole().map(normalize_name).collect(),
            faces: faces.map(normalize_name).collect(),
        }
    }

    fn of(card: &DeckCard) -> Self {
        let line = (card.zone, card.finish, card.proxy, card.quantity);
        Self {
            oracle: card.oracle_id.clone(),
            ..Self::new(line, &card.name, card.printing.as_ref())
        }
    }

    fn asked(card: &NewDeckCard) -> Self {
        let line = (card.zone, card.finish, card.proxy, card.quantity);
        Self::new(line, &card.name, card.printing.as_ref())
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
    let pending = all
        .iter()
        .filter(|row| row.oracle.is_none() && row.key.0 == zone);
    let pending = pending.filter(|row| row.faces.iter().any(|face| face == name));
    faced.extend(pending.map(|row| card_of(row, all, dice)));
    Owners {
        whole,
        faces: faced,
        is_shown: known().any(|(row, _)| row.names[..2].iter().any(|other| other == name)),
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
        // A linha que ia sair pode segurar uma cópia, por exibir um nome que a lista
        // usa. Essa cópia sai de outra, que pode ser proxy ou não.
        let is_held = |key: &Key| {
            let mut same = old.iter().filter(|row| row.key == *key);
            let is_shown = |row: &Row| row.printing.is_some() && row.names[0] != row.names[1];
            now.get(key) == Some(&1) && same.any(is_shown)
        };
        let held = |proxy: bool| {
            let rows = now.keys().filter(|key| key.3 == proxy && is_held(key));
            u64::try_from(rows.count()).unwrap()
        };
        let (proxies, expected) = (count(&now, true), room.min(count(&owned, true)));
        if proxies > expected + held(true) || proxies + held(false) < expected {
            return Err("número de proxies");
        }
        let is_listed = |(key, quantity): (&Key, &u64)| {
            key.3 || is_held(key) || wanted.get(key).is_some_and(|most| quantity <= most)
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
            let (mut missing, mut stayed) = (0, held(true));
            for row in old.iter().filter(|row| !row.key.3) {
                let stays = left.min(row.quantity);
                left -= stays;
                let has = now.get(&row.key).copied().unwrap_or(0);
                // A que só tem nome pode ganhar edição.
                if row.printing.is_some() {
                    missing += stays.saturating_sub(has);
                    stayed += u64::from(stays == 0 && has == 1);
                }
            }
            if missing > stayed {
                return Err("a lista sem edição trocou uma linha");
            }
        }
    }
    Ok(())
}

/// A exceção do `CONTRACTS.md`: a carta ficou com menos cópias do que os nomes
/// usados sem edição que só as linhas dela exibiam.
fn is_short(dice: &Dice, before: &[Row], list: &[Row], after: &[Row]) -> bool {
    let all: Vec<_> = before.iter().chain(list).collect();
    let loose: BTreeSet<_> = all
        .iter()
        .filter(|row| row.oracle.is_none())
        .map(|row| &row.names[0])
        .collect();
    let stored = |oracle: &String, name: &String, is_face: bool| {
        dice.1.iter().any(|(other, stored)| {
            let stored = normalize_name(stored);
            let is_found = if is_face {
                faces(&stored).any(|face| face == name)
            } else {
                stored == *name
            };
            is_found && other == oracle
        })
    };
    let mut shown = BTreeMap::<_, BTreeSet<&String>>::new();
    for row in before.iter().filter(|row| row.oracle.is_some()) {
        let (name, oracle) = (&row.names[0], row.oracle.as_ref().unwrap());
        // O que a própria lista exibe volta com ela.
        let mut listed = list.iter().filter(|other| other.oracle == row.oracle);
        if listed.any(|other| other.names[0] == *name) {
            continue;
        }
        let wins = ZONES.iter().any(|zone| {
            let owners = owners(name, zone.code(), &all, dice);
            owners.whole.len() == 1 && owners.faces.iter().any(|card| card != oracle)
        });
        let is_kept = *name != row.names[1] && (wins || !stored(oracle, name, false));
        let mut unsaved = faces(name)
            .map(str::to_owned)
            .filter(|face| !stored(oracle, face, true));
        if is_kept && loose.contains(name) || unsaved.any(|face| loose.contains(&face)) {
            let names = shown.entry((row.key.0, &row.oracle)).or_default();
            names.insert(name);
        }
    }
    shown.into_iter().any(|((zone, oracle), names)| {
        let same = after.iter();
        let same = same.filter(|row| row.key.0 == zone && row.oracle == *oracle);
        let copies: u64 = same.map(|row| row.quantity).sum();
        copies < u64::try_from(names.len()).unwrap()
    })
}

/// Faz uma gravação sorteada no banco e no modelo.
fn write(dice: &mut Dice, store: &mut Store, deck: &DeckId, lines: &mut Model) -> CardsWritten {
    let cards = store.read_deck(deck).unwrap().cards;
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
            enter(Row::asked(&new).key, new.quantity);
            store.add_card(deck, &new)
        }
        2 => {
            let zone = dice.pick(&ZONES);
            for card in &picked {
                let key = Row::of(card).key;
                enter((zone.code(), key.1, key.2, key.3), card.quantity);
            }
            store.move_cards(&ids, zone)
        }
        3 => {
            let proxy = dice.one_in(2);
            for card in &picked {
                let key = Row::of(card).key;
                enter((key.0, key.1, key.2, proxy), card.quantity);
            }
            store.set_cards_proxy(&ids, proxy)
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
                let printing = dice.edition(name, *others).printing.unwrap();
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

/// Importa uma lista sorteada duas vezes: a segunda não muda nada, fora a exceção.
fn import(dice: &mut Dice, store: &mut Store, deck: &DeckId) -> CardsWritten {
    let (loose, proxy) = (dice.one_in(2), dice.one_in(3));
    let size = 1 + dice.roll(6);
    let list: Vec<_> = (0..size).map(|_| dice.card(loose, proxy)).collect();
    let asked: Vec<_> = list.iter().map(Row::asked).collect();
    let before = rows(store, deck);
    let written = store.replace_cards(deck, &list).unwrap();
    let left = rows(store, deck);
    let after = model(&left);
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
    if is_short(dice, &before, &asked, &left) {
        return written;
    }
    let again = store.replace_cards(deck, &list).unwrap();
    assert_eq!(again, CardsWritten::default(), "de novo: {}", case());
    written
}

pub(crate) fn run() {
    for seed in 1..=40 {
        let mut dice = Dice(0x9E37_79B9_7F4A_7C15 ^ seed, BTreeSet::new());
        let mut store = Store::new(Connection::open_in_memory().unwrap()).unwrap();
        let deck = store.create_deck("Deck", Some("modern")).unwrap().id;
        let other = store.create_deck("Outro", None).unwrap().id;
        for _ in 0..5 {
            store.add_card(&other, &dice.card(true, true)).unwrap();
        }
        let mut untouched = model(&rows(&store, &other));
        // O que uma tela teria, só com o que cada gravação devolve.
        let mut screen = BTreeMap::new();
        for step in 0..60 {
            // O outro deck ensina nomes ao aparelho.
            if dice.one_in(4) {
                store.add_card(&other, &dice.card(true, true)).unwrap();
                untouched = model(&rows(&store, &other));
            }
            let mut lines = model(&rows(&store, &deck));
            let written = if dice.one_in(2) {
                let written = import(&mut dice, &mut store, &deck);
                lines = model(&rows(&store, &deck));
                written
            } else {
                write(&mut dice, &mut store, &deck, &mut lines)
            };
            let summary = store.read_deck(&deck).unwrap();
            let found = model(&summary.cards.iter().map(Row::of).collect::<Vec<_>>());
            assert_eq!(found, lines, "semente {seed}, passo {step}");
            assert_eq!(found.len(), summary.cards.len(), "linha repetida");
            assert_eq!(summary.summary.card_count, lines.values().sum::<u64>());
            // Mudou alguma linha, então vem o resumo do deck, já certo.
            let wrote = !(written.changed.is_empty() && written.removed.is_empty());
            let decks: &[_] = if wrote {
                std::slice::from_ref(&summary.summary)
            } else {
                &[]
            };
            assert_eq!(written.decks, decks, "semente {seed}, passo {step}");
            for id in &written.removed {
                screen.remove(id);
            }
            screen.extend(written.changed.into_iter().map(|c| (c.id.clone(), c)));
            let cards = summary.cards.into_iter().map(|c| (c.id.clone(), c));
            assert_eq!(screen, cards.collect(), "semente {seed}, passo {step}");
        }
        assert_eq!(model(&rows(&store, &other)), untouched);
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
