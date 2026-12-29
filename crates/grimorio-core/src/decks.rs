//! Decks: o que as telas pedem ao banco e o que recebem de volta.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::card_meta::{Color, is_basic_by_type_line, is_basic_land_name};
use crate::csv::CardFinish;
use crate::deck_import::CardZone;
use crate::format_rules::{CopyLimit, CopyRules, copy_limit};
use crate::storage::Reply;
use crate::tags::{TagEdit, TagKey};
use crate::text::normalize_name;

/// Identificador de um deck, um uuid criado no aparelho.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DeckId(pub String);

/// Identificador de uma linha de deck, um uuid criado no aparelho.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DeckCardId(pub String);

/// Dados de uma impressão, vindos do Scryfall.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Printing {
    /// Id do Scryfall, que separa edição, número e idioma.
    pub id: String,
    /// A carta, em qualquer impressão. Nas impressões reversíveis, o da
    /// primeira face.
    pub oracle_id: String,
    pub set_code: String,
    pub collector_number: String,
    pub lang: String,
    /// Nome em inglês, com as duas faces: "Fire // Ice".
    pub name: String,
    /// Nome impresso, quando não é o inglês: o do idioma da carta ou, em inglês, o de
    /// sabor, como "Golbez, Clad In Darkness".
    pub printed_name: Option<String>,
    pub type_line: String,
    /// `oracle_text` em inglês, nunca o texto impresso.
    pub oracle_text: String,
    pub mana_cost: String,
    pub mana_value: f64,
    pub colors: Vec<Color>,
    pub color_identity: Vec<Color>,
    pub layout: String,
    /// O verso tem imagem própria.
    pub has_back: bool,
}

/// Um deck na lista de decks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckSummary {
    pub id: DeckId,
    pub name: String,
    pub format: Option<String>,
    /// Existe só no programa, sem as cartas físicas.
    pub is_virtual: bool,
    /// Impressão escolhida como capa.
    pub cover: Option<String>,
    /// Impressão do comandante, para quando não há capa escolhida.
    pub commander: Option<String>,
    /// Cópias em todas as zonas.
    pub card_count: u64,
    /// Cores do deck, na ordem WUBRG. Vale a identidade nos formatos que a usam.
    pub colors: Vec<Color>,
}

/// Uma linha do deck.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeckCard {
    pub id: DeckCardId,
    pub deck_id: DeckId,
    pub zone: CardZone,
    /// Nome como o usuário o vê.
    pub name: String,
    pub quantity: u32,
    pub finish: CardFinish,
    pub proxy: bool,
    pub oracle_id: Option<String>,
    /// `None` na carta pendente, que só tem nome.
    pub printing_id: Option<String>,
    /// `None` na carta pendente e enquanto os dados não chegaram do Scryfall.
    pub printing: Option<Printing>,
    /// Quando entrou, em milissegundos desde 1970, pelo relógio do aparelho.
    pub added_at: i64,
    /// Na ordem em que foram postas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<TagKey>,
}

/// O que faz duas linhas de um deck serem uma só: a zona, o acabamento, a marca de proxy
/// e a impressão ou, sem ela, o nome. O banco nunca guarda duas iguais. É um texto só
/// para não pesar na página: cada tipo novo de chave traz outra cópia do mapa.
pub fn line_key(card: &DeckCard) -> String {
    let (kind, printing) = match &card.printing_id {
        Some(id) => ("id", id.clone()),
        None => ("nome", normalize_name(&card.name)),
    };
    let proxy = if card.proxy { "proxy" } else { "" };
    [
        card.zone.code(),
        card.finish.code(),
        proxy,
        kind,
        &*printing,
    ]
    .join(":")
}

/// Muda as linhas citadas como o banco as muda: a que fica com zero sai, e a que fica
/// igual a outra soma nela e sai. É o que a tela mostra enquanto a gravação não volta.
/// Um teste do banco confere que os dois dão o mesmo.
pub fn edit_lines(cards: &mut Vec<DeckCard>, ids: &[DeckCardId], change: impl Fn(&mut DeckCard)) {
    let mut turns = HashMap::new();
    for (turn, id) in ids.iter().enumerate() {
        turns.entry(id.0.clone()).or_insert(turn);
    }
    // Na ordem do pedido: de duas que ficam iguais, a primeira é a que fica.
    let mut places = vec![None; ids.len()];
    for (at, card) in cards.iter().enumerate() {
        if let Some(turn) = turns.get(&card.id.0) {
            places[*turn] = Some(at);
        }
    }
    let mut moved = Vec::new();
    let mut is_leaving = vec![false; cards.len()];
    for at in places.into_iter().flatten() {
        let before = line_key(&cards[at]);
        change(&mut cards[at]);
        if line_key(&cards[at]) != before {
            moved.push(at);
            is_leaving[at] = true;
        }
    }
    if !moved.is_empty() {
        let mut lines = HashMap::new();
        for (at, card) in cards.iter().enumerate() {
            if !is_leaving[at] {
                lines.insert(line_key(card), at);
            }
        }
        for at in moved {
            let twin = *lines.entry(line_key(&cards[at])).or_insert(at);
            if twin != at {
                let quantity = std::mem::take(&mut cards[at].quantity);
                let twin = &mut cards[twin];
                twin.quantity = twin.quantity.saturating_add(quantity);
            }
        }
    }
    cards.retain(|card| card.quantity > 0);
}

/// O que a linha leva quando a carta não cabe em nenhuma do deck.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLine {
    pub id: DeckCardId,
    pub deck_id: DeckId,
    pub added_at: i64,
}

/// O que [`add_lines`] fez.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Added {
    /// O lugar da linha que ficou com cada carta. `None` na de que não coube nenhuma cópia.
    pub places: Vec<Option<usize>>,
    pub left_out: Vec<LeftOut>,
}

/// Soma uma carta às linhas do deck, na ordem dele, e devolve o lugar da que ficou com as
/// cópias. `None` se nenhuma cabe no limite do formato, ou se a soma não cabe em 32 bits, e então
/// nada muda. A regra está em [`add_lines`].
pub fn add_line(
    format: Option<&str>,
    cards: &mut Vec<DeckCard>,
    new: &NewDeckCard,
    line: NewLine,
) -> Option<usize> {
    let added = add_lines(format, cards, [(new, line)]).ok()?;
    added.places.into_iter().next().flatten()
}

/// Soma cartas às linhas do deck, uma depois da outra, e devolve o lugar da linha que ficou
/// com cada uma. É a regra de `add_card` e `add_cards`. Se uma soma não cabe em 32 bits,
/// nada muda, e o erro é o lugar da carta em `new`.
///
/// De cada carta entram as cópias que cabem no limite do formato, pela ordem de `new`, e o que
/// sobra volta em [`Added::left_out`].
///
/// A carta pedida ([`NewPrinting::Asked`]) e a que só tem nome ficam na linha idêntica, ou
/// entram no fim. A sugerida fica na linha que a carta já tem na mesma zona, com o mesmo
/// acabamento e a mesma marca de proxy, em qualquer edição: a de mais cópias e, no empate,
/// a primeira. Se essa for pendente e a zona não tiver a carta com edição, ela ganha a
/// sugerida.
///
/// As linhas da mesma impressão ficam com os dados que a carta nova traz, como no banco.
pub fn add_lines<'a>(
    format: Option<&str>,
    cards: &mut Vec<DeckCard>,
    new: impl IntoIterator<Item = (&'a NewDeckCard, NewLine)>,
) -> Result<Added, usize> {
    let mut lines = Lines::new(cards.clone());
    let mut places = Vec::new();
    let mut parts = Vec::new();
    for (at, (new, line)) in new.into_iter().enumerate() {
        let (place, part) = lines.add(format, new, line).ok_or(at)?;
        places.push(place);
        parts.push(part);
    }
    *cards = lines.cards;
    let left_out = sum_parts(format, cards, &parts);
    Ok(Added { places, left_out })
}

/// Quantas cópias de um pedido entraram, e quantas não couberam.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// A linha pedida. A quantidade dela não conta.
    pub card: DeckCard,
    pub entered: u32,
    pub left_out: u32,
}

/// O que não coube, uma vez por carta, na ordem do pedido. `cards` é o deck como ficou.
pub fn sum_parts(format: Option<&str>, cards: &[DeckCard], parts: &[Part]) -> Vec<LeftOut> {
    if parts.iter().all(|part| part.left_out == 0) {
        return Vec::new();
    }
    let asked = parts.iter().map(|part| &part.card);
    let all: Vec<_> = asked.chain(cards).collect();
    let keys: Vec<_> = all.iter().map(|card| card.key()).collect();
    let groups = group_cards(&keys);
    let mut found: Vec<LeftOut> = Vec::new();
    let mut places = BTreeMap::new();
    for (part, group) in parts.iter().zip(&groups) {
        if part.left_out == 0 || places.contains_key(group) {
            continue;
        }
        let same = all.iter().zip(&groups).filter(|(_, other)| *other == group);
        let same: Vec<_> = same.map(|(card, _)| *card).collect();
        let CopyLimit::AtMost(limit) = limit_of(format, &same) else {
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
            sum.entered = sum.entered.saturating_add(part.entered);
            sum.left_out = sum.left_out.saturating_add(part.left_out);
        }
    }
    found
}

/// Quantas cópias da carta de `card` ainda cabem no deck. A gravação usa a mesma conta: a tela
/// sabe por ela se o "+" vale. `card` pode ser uma linha do deck ou uma por entrar
/// ([`NewDeckCard::line`]), e a quantidade e a zona dela não contam. O maybeboard não tem limite,
/// e não gasta o das outras zonas.
pub fn room_for(format: Option<&str>, cards: &[DeckCard], card: &DeckCard) -> CopyLimit {
    let counted: Vec<_> = cards.iter().collect();
    room_among(format, &counted, card)
}

fn room_among(format: Option<&str>, cards: &[&DeckCard], card: &DeckCard) -> CopyLimit {
    let cards = cards.iter().filter(|card| card.zone != CardZone::Maybe);
    let mut all: Vec<&DeckCard> = cards.copied().collect();
    all.push(card);
    let keys: Vec<_> = all.iter().map(|card| card.key()).collect();
    let groups = group_cards(&keys);
    let same = all.iter().zip(&groups);
    let same = same.filter(|(_, group)| groups.last() == Some(group));
    let mut same: Vec<_> = same.map(|(card, _)| *card).collect();
    let CopyLimit::AtMost(limit) = limit_of(format, &same) else {
        return CopyLimit::Unlimited;
    };
    same.pop();
    let copies = same.iter().map(|card| card.quantity);
    let copies = copies.fold(0, u32::saturating_add);
    CopyLimit::AtMost(limit.saturating_sub(copies))
}

/// O limite de uma carta, por todas as linhas dela. Quem tem os dados da carta o sabe; a pendente
/// só tem o nome.
pub fn limit_of(format: Option<&str>, same: &[&DeckCard]) -> CopyLimit {
    let known = same.iter().find(|card| card.printing.is_some());
    let card = known.or(same.first());
    card.map_or(CopyLimit::Unlimited, |card| card.copy_limit(format))
}

/// As linhas de um deck, com um índice do que liga umas às outras. Sem ele, cada carta
/// somada compararia os nomes do deck inteiro.
struct Lines {
    cards: Vec<DeckCard>,
    keys: Vec<CardKey>,
    /// As linhas que têm, ou já tiveram, cada impressão, carta, nome ou face.
    places: HashMap<String, Vec<usize>>,
}

impl Lines {
    fn new(cards: Vec<DeckCard>) -> Self {
        let mut lines = Self {
            keys: cards.iter().map(DeckCard::key).collect(),
            cards,
            places: HashMap::new(),
        };
        for at in 0..lines.cards.len() {
            lines.note(at);
        }
        lines
    }

    fn note(&mut self, at: usize) {
        for tie in self.keys[at].ties() {
            let places = self.places.entry(tie).or_default();
            if !places.contains(&at) {
                places.push(at);
            }
        }
    }

    fn set_printing(&mut self, at: usize, printing: &Printing) {
        let card = &mut self.cards[at];
        card.oracle_id = Some(printing.oracle_id.clone());
        card.printing_id = Some(printing.id.clone());
        card.printing = Some(printing.clone());
        self.keys[at] = card.key();
        self.note(at);
    }

    /// As linhas ligadas a `key`, direta ou indiretamente, na ordem do deck. Nenhuma das
    /// outras muda o que [`group_cards`] diz destas.
    fn near(&self, key: &CardKey) -> Vec<usize> {
        let mut near = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut ties = key.ties();
        while let Some(tie) = ties.pop() {
            for &at in self.places.get(&tie).into_iter().flatten() {
                if near.insert(at) {
                    ties.extend(self.keys[at].ties());
                }
            }
            seen.insert(tie);
            ties.retain(|tie| !seen.contains(tie));
        }
        near.into_iter().collect()
    }

    /// `None` se a soma não cabe em 32 bits.
    fn add(
        &mut self,
        format: Option<&str>,
        new: &NewDeckCard,
        line: NewLine,
    ) -> Option<(Option<usize>, Part)> {
        let printing = new.printing.as_ref().map(NewPrinting::printing);
        let mut entry = new.line(line);
        let key = entry.key();
        let near = self.near(&key);
        if let Some(printing) = printing {
            for &at in &near {
                if self.cards[at].printing_id.as_ref() == Some(&printing.id) {
                    self.set_printing(at, printing);
                }
            }
        }
        if entry.zone != CardZone::Maybe {
            let near: Vec<_> = near.iter().map(|&at| &self.cards[at]).collect();
            if let CopyLimit::AtMost(room) = room_among(format, &near, &entry) {
                entry.quantity = entry.quantity.min(room);
            }
        }
        let part = Part {
            entered: entry.quantity,
            left_out: new.quantity - entry.quantity,
            card: entry.clone(),
        };
        if part.entered == 0 {
            return Some((None, part));
        }
        let (found, is_filled) = if matches!(new.printing, Some(NewPrinting::Suggested(_))) {
            self.suggested(&near, &entry, key)
        } else {
            let same = line_key(&entry);
            let mut all = near.iter().copied();
            (all.find(|&at| line_key(&self.cards[at]) == same), false)
        };
        let Some(at) = found else {
            self.keys.push(entry.key());
            self.cards.push(entry);
            self.note(self.cards.len() - 1);
            return Some((Some(self.cards.len() - 1), part));
        };
        let card = &mut self.cards[at];
        card.quantity = card.quantity.checked_add(entry.quantity)?;
        if is_filled && let Some(printing) = printing {
            card.name = entry.name;
            self.set_printing(at, printing);
        }
        Some((Some(at), part))
    }

    /// A linha que recebe a carta sugerida, entre as de `near`, e se ela ganha a edição.
    fn suggested(&self, near: &[usize], entry: &DeckCard, key: CardKey) -> (Option<usize>, bool) {
        let mut keys: Vec<_> = near.iter().map(|&at| self.keys[at].clone()).collect();
        keys.push(key);
        let groups = group_cards(&keys);
        let same: Vec<_> = near
            .iter()
            .zip(&groups)
            .filter(|(_, group)| groups.last() == Some(group))
            .map(|(&at, _)| (at, &self.cards[at]))
            .filter(|(_, card)| card.zone == entry.zone)
            .collect();
        // `min_by_key` fica com a primeira das iguais.
        let found = same
            .iter()
            .filter(|(_, card)| card.finish == entry.finish && card.proxy == entry.proxy)
            .min_by_key(|(_, card)| std::cmp::Reverse(card.quantity));
        let is_pending = same.iter().all(|(_, card)| card.printing_id.is_none());
        (found.map(|(at, _)| *at), is_pending)
    }
}

/// O que diz se duas linhas são a mesma carta, em qualquer impressão. Quem
/// compara é [`group_cards`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CardKey {
    printing_id: Option<String>,
    oracle_id: Option<String>,
    /// Normalizados e inteiros: o exibido, o inglês e o impresso.
    names: Vec<String>,
    /// As faces dos nomes que têm mais de uma.
    faces: Vec<String>,
}

impl CardKey {
    /// A linha pode ter os ids sem ter os dados da impressão.
    pub fn new(
        name: &str,
        printing_id: Option<&str>,
        oracle_id: Option<&str>,
        printing: Option<&Printing>,
    ) -> Self {
        let english = printing.map(|printing| &*printing.name);
        let printed = printing.and_then(|printing| printing.printed_name.as_deref());
        let mut key = Self {
            printing_id: printing_id.map(str::to_owned),
            oracle_id: oracle_id.map(str::to_owned),
            names: Vec::new(),
            faces: Vec::new(),
        };
        for name in [Some(name), english, printed].into_iter().flatten() {
            key.add_name(name);
        }
        key
    }

    /// Acrescenta um nome por que a carta também é achada.
    pub fn add_name(&mut self, name: &str) {
        let add = |to: &mut Vec<String>, name: &str| {
            let name = normalize_name(name);
            if !name.is_empty() && !to.contains(&name) {
                to.push(name);
            }
        };
        add(&mut self.names, name);
        if name.contains(" // ") {
            name.split(" // ")
                .for_each(|face| add(&mut self.faces, face));
        }
    }

    /// Tem impressão ou carta, e não só nome.
    pub fn is_known(&self) -> bool {
        self.printing_id.is_some() || self.oracle_id.is_some()
    }

    pub fn oracle_id(&self) -> Option<&str> {
        self.oracle_id.as_deref()
    }

    /// O que pode ligar a linha a outra, em [`group_cards`] ou por serem idênticas.
    fn ties(&self) -> Vec<String> {
        let tie = |kind: &str, text: &String| format!("{kind}:{text}");
        let names = self.names.iter().chain(&self.faces);
        let mut ties: Vec<_> = names.map(|name| tie("nome", name)).collect();
        ties.extend(self.printing_id.iter().map(|id| tie("impressão", id)));
        ties.extend(self.oracle_id.iter().map(|id| tie("carta", id)));
        // O nome só com símbolos fica vazio.
        if ties.is_empty() {
            ties.push(tie("nome", &String::new()));
        }
        ties
    }

    /// Os nomes inteiros, normalizados.
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// As faces, normalizadas.
    pub fn faces(&self) -> &[String] {
        &self.faces
    }
}

/// Separa as linhas por carta: devolve o número do grupo de cada uma.
///
/// São a mesma carta as linhas com a mesma impressão ou com o mesmo `oracle_id`.
/// O nome só serve para achar a carta de quem não tem `oracle_id`: primeiro por
/// nome inteiro, depois por face. Se serve a cartas diferentes, a linha fica à
/// parte, só com as de mesmo nome. Nunca junta duas cartas conhecidas.
pub fn group_cards(keys: &[CardKey]) -> Vec<usize> {
    let mut groups = Groups((0..keys.len()).collect());
    let mut owners = BTreeMap::new();
    for (at, key) in keys.iter().enumerate() {
        let printing = key.printing_id.as_ref().map(|id| (0, id));
        let oracle = key.oracle_id.as_ref().map(|id| (1, id));
        for id in printing.into_iter().chain(oracle) {
            groups.join(at, *owners.entry(id).or_insert(at));
        }
    }
    let with_oracle = (0..keys.len()).filter(|&at| keys[at].oracle_id.is_some());
    let known: BTreeSet<usize> = with_oracle.map(|at| groups.of(at)).collect();
    let (known, loose): (Vec<usize>, Vec<usize>) =
        (0..keys.len()).partition(|&at| known.contains(&groups.of(at)));

    // As sem carta e de mesmo nome andam juntas.
    let mut owners = BTreeMap::new();
    for &at in &loose {
        for name in &keys[at].names {
            groups.join(at, *owners.entry(name).or_insert(at));
        }
    }
    let rest = groups.adopt(keys, &loose, &known, |key| &key.names);
    let rest = groups.adopt(keys, &rest, &known, |key| &key.faces);
    groups.adopt(keys, &rest, &rest, |key| &key.faces);
    (0..keys.len()).map(|at| groups.of(at)).collect()
}

/// Cada linha aponta para outra do grupo, até a primeira dele.
struct Groups(Vec<usize>);

impl Groups {
    fn of(&self, mut at: usize) -> usize {
        while self.0[at] != at {
            at = self.0[at];
        }
        at
    }

    fn join(&mut self, one: usize, other: usize) {
        let (one, other) = (self.of(one), self.of(other));
        self.0[one.max(other)] = one.min(other);
    }

    /// Põe cada grupo de `loose` no único grupo de `cards` que tem o nome dele.
    /// Devolve as linhas cujo nome não está em nenhum.
    fn adopt(
        &mut self,
        keys: &[CardKey],
        loose: &[usize],
        cards: &[usize],
        names: fn(&CardKey) -> &[String],
    ) -> Vec<usize> {
        let mut owners: BTreeMap<&String, BTreeSet<usize>> = BTreeMap::new();
        for &at in cards {
            for name in names(&keys[at]) {
                owners.entry(name).or_default().insert(self.of(at));
            }
        }
        let mut found: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
        for &at in loose {
            let group = found.entry(self.of(at)).or_default();
            let cards = keys[at].names.iter().filter_map(|name| owners.get(name));
            group.extend(cards.flatten());
        }
        let is_lost = |at: &usize| found[&self.of(*at)].is_empty();
        let rest = loose.iter().copied().filter(is_lost).collect();
        for (group, cards) in &found {
            if let (Some(&card), 1) = (cards.first(), cards.len()) {
                self.join(*group, card);
            }
        }
        rest
    }
}

impl DeckCard {
    pub fn key(&self) -> CardKey {
        CardKey::new(
            &self.name,
            self.printing_id.as_deref(),
            self.oracle_id.as_deref(),
            self.printing.as_ref(),
        )
    }

    fn copy_limit(&self, format: Option<&str>) -> CopyLimit {
        let printing = self.printing.as_ref();
        let type_line = printing.map(|p| p.type_line.as_str());
        let name = printing.map_or(self.name.as_str(), |p| &p.name);
        let rules = CopyRules {
            english_name: Some(name),
            oracle_text: printing.map(|p| p.oracle_text.as_str()),
            is_basic: match type_line {
                Some(line) => is_basic_by_type_line(Some(line)),
                None => is_basic_land_name(Some(name)),
            },
        };
        copy_limit(format, rules)
    }
}

/// Um deck aberto.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Deck {
    pub summary: DeckSummary,
    /// Na ordem em que entraram. A tela ordena com `card_sort`.
    pub cards: Vec<DeckCard>,
}

/// Mudança nos dados de um deck.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeckChange {
    Name(String),
    /// Texto livre. Vazio é o mesmo que `None`.
    Format(Option<String>),
    /// Id da impressão da capa.
    Cover(Option<String>),
    Virtual(bool),
}

/// Carta a gravar num deck.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewDeckCard {
    pub name: String,
    pub zone: CardZone,
    pub quantity: u32,
    /// Acabamento. Na lista importada, a pendente comum (`Nonfoil`) fica com o da
    /// linha pronta.
    pub finish: CardFinish,
    pub proxy: bool,
    /// `None` grava a carta como pendente.
    pub printing: Option<NewPrinting>,
}

impl NewDeckCard {
    /// A linha que ela seria sozinha.
    pub fn line(&self, line: NewLine) -> DeckCard {
        let printing = self.printing.as_ref().map(NewPrinting::printing);
        DeckCard {
            id: line.id,
            deck_id: line.deck_id,
            zone: self.zone,
            name: self.name.clone(),
            quantity: self.quantity,
            finish: self.finish,
            proxy: self.proxy,
            oracle_id: printing.map(|printing| printing.oracle_id.clone()),
            printing_id: printing.map(|printing| printing.id.clone()),
            printing: printing.cloned(),
            added_at: line.added_at,
            tags: Vec::new(),
        }
    }
}

/// A impressão de uma carta a gravar, com quem a escolheu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum NewPrinting {
    /// Pedida pela lista, ou vista e aceita pelo usuário: é nela que a carta fica.
    Asked(Printing),
    /// Achada para uma linha que não diz edição: só vale quando o deck não tem linha
    /// que receba a carta.
    Suggested(Printing),
}

impl NewPrinting {
    pub fn printing(&self) -> &Printing {
        match self {
            Self::Asked(printing) | Self::Suggested(printing) => printing,
        }
    }

    pub fn into_printing(self) -> Printing {
        match self {
            Self::Asked(printing) | Self::Suggested(printing) => printing,
        }
    }

    /// A impressão, se só foi sugerida.
    pub fn suggestion(&self) -> Option<&Printing> {
        match self {
            Self::Asked(_) => None,
            Self::Suggested(printing) => Some(printing),
        }
    }
}

/// Impressão nova de uma linha: troca de edição ou carta pendente identificada.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrintingChange {
    pub card: DeckCardId,
    pub printing: Printing,
    /// `None` mantém o nome da linha.
    pub name: Option<String>,
    /// `None` mantém o acabamento da linha.
    pub finish: Option<CardFinish>,
}

/// Carta com mais cópias do que o formato aceita: já passava antes, ou passou por mudança de
/// formato ou por ficha que chegou. Nada é cortado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverLimit {
    pub deck_id: DeckId,
    pub name: String,
    /// Cópias em todas as impressões e zonas, menos o maybeboard.
    pub copies: u64,
    pub limit: u32,
}

/// Carta que não coube inteira no limite do formato. A pessoa tem de saber: nenhuma tela pode
/// deixar de mostrá-la.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub deck_id: DeckId,
    pub name: String,
    /// Das cópias pedidas, as que entraram.
    pub entered: u32,
    /// As que não entraram.
    pub left_out: u32,
    pub limit: u32,
}

/// O que uma gravação mudou, para a tela não reler o resto.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CardsWritten {
    /// Linhas novas ou alteradas, já como ficaram. Inclui as que só ganharam dados
    /// novos da impressão.
    pub changed: Vec<DeckCard>,
    /// Linhas que saíram, inclusive as que se juntaram a outra.
    pub removed: Vec<DeckCardId>,
    /// Os decks dessas linhas, já com a contagem e as cores novas.
    pub decks: Vec<DeckSummary>,
    /// Entre as cartas de `changed`, as que estão acima do limite.
    pub over_limit: Vec<OverLimit>,
    /// O que não coube, uma vez por carta, na ordem do pedido. Vazio quando tudo coube.
    #[serde(default)]
    pub left_out: Vec<LeftOut>,
}

/// O deck depois de uma mudança.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeckWritten {
    pub deck: DeckSummary,
    /// Ao mudar o formato, todas as cartas acima do limite novo.
    pub over_limit: Vec<OverLimit>,
}

/// Decks guardados no aparelho.
///
/// Cada gravação é uma transação: ou entra inteira, ou nada muda. Um id que não
/// existe mais desfaz a chamada toda, com `StoreError::NotFound`.
pub trait DeckStore {
    /// Todos os decks, na ordem do usuário.
    fn list(&self) -> Reply<Vec<DeckSummary>>;
    fn read(&self, deck: DeckId) -> Reply<Deck>;
    /// O deck novo entra no começo da lista.
    fn create(&self, name: String, format: Option<String>) -> Reply<DeckSummary>;
    fn update(&self, deck: DeckId, change: DeckChange) -> Reply<DeckWritten>;
    /// Os decks citados vão para o começo, nesta ordem.
    fn reorder(&self, decks: Vec<DeckId>) -> Reply<()>;
    fn delete(&self, deck: DeckId) -> Reply<()>;

    /// Uma linha só, a que [`add_line`] diz. A soma que não cabe em 32 bits é erro, com o
    /// nome da carta.
    fn add_card(&self, deck: DeckId, card: NewDeckCard) -> Reply<CardsWritten>;
    /// O mesmo que um `add_card` por carta, na ordem, mas tudo ou nada e com uma resposta só.
    /// O erro diz a posição da carta na lista e o nome dela.
    fn add_cards(&self, deck: DeckId, cards: Vec<NewDeckCard>) -> Reply<CardsWritten>;
    /// Zero remove a linha.
    fn set_quantity(&self, card: DeckCardId, quantity: u32) -> Reply<CardsWritten>;
    fn remove_cards(&self, cards: Vec<DeckCardId>) -> Reply<CardsWritten>;
    fn clear(&self, deck: DeckId) -> Reply<CardsWritten>;
    /// Como as duas seguintes, junta só as linhas que ficarem idênticas.
    fn move_cards(&self, cards: Vec<DeckCardId>, zone: CardZone) -> Reply<CardsWritten>;
    fn set_proxy(&self, cards: Vec<DeckCardId>, proxy: bool) -> Reply<CardsWritten>;
    /// Põe e tira etiquetas de cada linha. A que não existe mais, para pôr, é `NotFound`.
    fn tag_cards(&self, cards: Vec<DeckCardId>, edit: TagEdit) -> Reply<CardsWritten>;
    fn set_printings(&self, changes: Vec<PrintingChange>) -> Reply<CardsWritten>;
    /// A quantidade da lista passa a ser a do deck para cada carta e zona que
    /// ela cita. O resto do deck fica como está.
    fn replace_cards(&self, deck: DeckId, cards: Vec<NewDeckCard>) -> Reply<CardsWritten>;

    /// Se há carta, nos decks ou na coleção, sem os dados da impressão e que valha pedir agora.
    /// Só lê o aparelho: a página pergunta antes de carregar a busca por causa delas.
    fn lacks_card_data(&self) -> Reply<bool>;
}

/// Cartas do deck acima do limite do formato, uma vez cada, entre as que
/// `wanted` aceita. O maybeboard não conta.
pub fn over_limit(
    format: Option<&str>,
    cards: &[DeckCard],
    wanted: impl Fn(&DeckCard) -> bool,
) -> Vec<OverLimit> {
    let counted: Vec<&DeckCard> = cards
        .iter()
        .filter(|card| card.zone != CardZone::Maybe)
        .collect();
    let keys: Vec<CardKey> = counted.iter().map(|card| card.key()).collect();
    let groups = group_cards(&keys);
    let mut seen = BTreeSet::new();
    let mut over = Vec::new();
    for (&card, group) in counted.iter().zip(&groups) {
        if !wanted(card) || !seen.insert(group) {
            continue;
        }
        let same = counted.iter().zip(&groups);
        let same = same.filter(|(_, other)| *other == group);
        let same: Vec<_> = same.map(|(other, _)| *other).collect();
        let CopyLimit::AtMost(limit) = limit_of(format, &same) else {
            continue;
        };
        let copies = same.iter().map(|other| u64::from(other.quantity)).sum();
        if copies > u64::from(limit) {
            over.push(OverLimit {
                deck_id: card.deck_id.clone(),
                name: card.name.clone(),
                copies,
                limit,
            });
        }
    }
    over
}

#[cfg(test)]
mod tests {
    use super::{
        CardKey, DeckCard, DeckCardId, DeckId, NewDeckCard, NewLine, NewPrinting, Printing,
        add_line, edit_lines, group_cards,
    };
    use crate::{csv::CardFinish, deck_import::CardZone};

    /// Id, zona, impressão (vazia na pendente), nome, cópias e proxy.
    fn line(
        id: &str,
        zone: CardZone,
        printing: &str,
        name: &str,
        quantity: u32,
        proxy: bool,
    ) -> DeckCard {
        DeckCard {
            id: DeckCardId(id.to_owned()),
            deck_id: DeckId("deck".to_owned()),
            zone,
            name: name.to_owned(),
            quantity,
            finish: CardFinish::Nonfoil,
            proxy,
            oracle_id: None,
            printing_id: Some(printing.to_owned()).filter(|id| !id.is_empty()),
            printing: None,
            added_at: 0,
            tags: Vec::new(),
        }
    }

    /// Soma a carta desta linha, com a edição pedida.
    fn put(cards: &mut Vec<DeckCard>, line: DeckCard) -> Option<usize> {
        let printing = line.printing_id.map(|id| {
            NewPrinting::Asked(Printing {
                id,
                oracle_id: "opt".to_owned(),
                set_code: String::new(),
                collector_number: String::new(),
                lang: "en".to_owned(),
                name: line.name.clone(),
                printed_name: None,
                type_line: String::new(),
                oracle_text: String::new(),
                mana_cost: String::new(),
                mana_value: 1.0,
                colors: Vec::new(),
                color_identity: Vec::new(),
                layout: String::new(),
                has_back: false,
            })
        });
        let new = NewDeckCard {
            name: line.name,
            zone: line.zone,
            quantity: line.quantity,
            finish: line.finish,
            proxy: line.proxy,
            printing,
        };
        let line = NewLine {
            id: line.id,
            deck_id: line.deck_id,
            added_at: line.added_at,
        };
        add_line(None, cards, &new, line)
    }

    fn shown(cards: &[DeckCard]) -> Vec<(&str, u32)> {
        cards.iter().map(|c| (&*c.id.0, c.quantity)).collect()
    }

    fn ids<const N: usize>(ids: [&str; N]) -> [DeckCardId; N] {
        ids.map(|id| DeckCardId(id.to_owned()))
    }

    #[test]
    fn a_new_card_joins_only_the_same_line() {
        use CardZone::{Main, Side};
        let mut cards = vec![
            line("a", Main, "opt", "Opt", 2, false),
            line("b", Main, "", "Fogo", 1, false),
        ];
        assert_eq!(
            put(&mut cards, line("n", Main, "opt", "Opt", 3, false)),
            Some(0)
        );
        assert_eq!(
            put(&mut cards, line("n", Main, "", "FOGO", 1, false)),
            Some(1)
        );
        assert_eq!(shown(&cards), [("a", 5), ("b", 2)]);
        // Outra zona, outra edição, proxy, e a pendente de mesmo nome: linha nova.
        for new in [
            line("c", Side, "opt", "Opt", 1, false),
            line("d", Main, "opt-2", "Opt", 1, false),
            line("e", Main, "opt", "Opt", 1, true),
            line("f", Main, "", "Opt", 1, false),
        ] {
            let last = cards.len();
            assert_eq!(put(&mut cards, new), Some(last));
        }
        assert_eq!(cards.len(), 6);
    }

    #[test]
    fn a_sum_that_does_not_fit_changes_nothing() {
        let mut cards = vec![line("a", CardZone::Main, "opt", "Opt", 2, false)];
        let before = cards.clone();
        let mut new = NewDeckCard {
            name: "Opt".to_owned(),
            zone: CardZone::Main,
            quantity: u32::MAX - 1,
            finish: CardFinish::Nonfoil,
            proxy: false,
            printing: None,
        };
        let entry = || NewLine {
            id: DeckCardId("n".to_owned()),
            deck_id: DeckId("deck".to_owned()),
            added_at: 7,
        };
        // A que só tem nome não procura a que tem edição: entra no fim, com o id dado.
        assert_eq!(add_line(None, &mut cards, &new, entry()), Some(1));
        assert_eq!((&*cards[1].id.0, cards[1].added_at), ("n", 7));
        assert_eq!(cards[0], before[0]);
        new.quantity = 2;
        let full = cards.clone();
        assert_eq!(add_line(None, &mut cards, &new, entry()), None);
        assert_eq!(cards, full);
        new.quantity = 1;
        assert_eq!(add_line(None, &mut cards, &new, entry()), Some(1));
        assert_eq!(shown(&cards), [("a", 2), ("n", u32::MAX)]);
    }

    #[test]
    fn editing_the_twin_of_a_moved_line_keeps_every_copy() {
        use CardZone::{Main, Side};
        let moved = || {
            let mut cards = vec![
                line("a", Main, "opt", "Opt", 2, false),
                line("b", Side, "opt", "Opt", 2, false),
                line("c", Side, "opt", "Opt", 1, true),
            ];
            edit_lines(&mut cards, &ids(["a"]), |card| card.zone = Side);
            cards
        };
        assert_eq!(shown(&moved()), [("b", 4), ("c", 1)]);
        let mut five = moved();
        edit_lines(&mut five, &ids(["b"]), |card| card.quantity = 5);
        assert_eq!(shown(&five), [("b", 5), ("c", 1)]);
        let mut none = moved();
        edit_lines(&mut none, &ids(["b"]), |card| card.quantity = 0);
        assert_eq!(shown(&none), [("c", 1)]);
        let mut proxy = moved();
        edit_lines(&mut proxy, &ids(["b"]), |card| card.proxy = true);
        assert_eq!(shown(&proxy), [("c", 5)]);
        // Feito de novo, não muda nada: é assim que se sabe que a gravação entrou.
        edit_lines(&mut proxy, &ids(["b"]), |card| card.proxy = true);
        assert_eq!(shown(&proxy), [("c", 5)]);
    }

    #[test]
    fn lines_that_become_equal_join_in_the_order_asked() {
        use CardZone::{Main, Maybe, Side};
        let mut cards = vec![
            line("a", Main, "", "Âncora", 1, false),
            line("b", Side, "", "ANCORA", 2, false),
            line("c", Maybe, "", "Ancora", 4, false),
            line("d", Maybe, "opt", "Ancora", 8, false),
        ];
        edit_lines(&mut cards, &ids(["b", "a", "b"]), |card| {
            card.zone = CardZone::Commander;
        });
        assert_eq!(shown(&cards), [("b", 3), ("c", 4), ("d", 8)]);
        // A que já estava lá fica, mesmo citada.
        edit_lines(&mut cards, &ids(["b", "c"]), |card| card.zone = Maybe);
        assert_eq!(shown(&cards), [("c", 7), ("d", 8)]);
    }

    /// Nomes separados por `|`: o exibido, o inglês e o impresso.
    fn key(names: &str, printing: &str, oracle: &str) -> CardKey {
        let mut names = names.split('|');
        let mut key = CardKey::new(
            names.next().unwrap(),
            Some(printing).filter(|id| !id.is_empty()),
            Some(oracle).filter(|id| !id.is_empty()),
            None,
        );
        for name in names {
            let other = CardKey::new(name, None, None, None);
            key.names.extend(other.names);
            key.faces.extend(other.faces);
        }
        key
    }

    #[test]
    fn lines_of_one_card() {
        let cases: [(&str, &[CardKey], &[usize]); 9] = [
            (
                "impressão e oracle_id",
                &[key("Opt", "a", "1"), key("X", "a", "2"), key("Y", "b", "2")],
                &[0, 0, 0],
            ),
            (
                "o nome não junta cartas conhecidas",
                &[key("Bind", "a", "1"), key("Bind", "b", "2")],
                &[0, 1],
            ),
            (
                "nome inteiro antes da face",
                &[
                    key("Bind // Liberate", "a", "1"),
                    key("bind", "", ""),
                    key("Bind", "b", "2"),
                    key("Liberate", "", ""),
                ],
                &[0, 1, 1, 0],
            ),
            (
                "nome impresso",
                &[key("Negate|Negate|Negar", "a", "1"), key("Negar", "", "")],
                &[0, 0],
            ),
            (
                "nome de duas cartas: à parte, com as de mesmo nome",
                &[
                    key("Um|Vinculo", "a", "1"),
                    key("Dois|Vinculo", "b", "2"),
                    key("Vinculo", "", ""),
                    key("VINCULO", "", ""),
                    // O empate não se decide pela face.
                    key("Vinculo // Outro", "c", "3"),
                ],
                &[0, 1, 2, 2, 4],
            ),
            (
                "face de duas cartas",
                &[
                    key("Fire // Ice", "a", "1"),
                    key("Fire // Water", "b", "2"),
                    key("Fire", "", ""),
                ],
                &[0, 1, 2],
            ),
            (
                "só pendentes",
                &[
                    key("Fire", "", ""),
                    key("Fire // Ice", "", ""),
                    key("Ice", "", ""),
                    key("Opt", "", ""),
                ],
                &[0, 0, 0, 3],
            ),
            (
                "impressão sem oracle_id",
                &[
                    key("Opt", "a", ""),
                    key("Opt", "", ""),
                    key("Opt", "b", "1"),
                ],
                &[0, 0, 0],
            ),
            (
                "sem nome",
                &[key("", "", ""), key("", "", ""), key("//", "", "")],
                &[0, 1, 2],
            ),
        ];
        for (name, keys, groups) in cases {
            assert_eq!(group_cards(keys), groups, "{name}");
            // A ordem das linhas não muda quem está com quem.
            let turned: Vec<_> = keys.iter().rev().cloned().collect();
            let mut other = group_cards(&turned);
            other.reverse();
            for (a, b) in groups.iter().zip(&other) {
                for (c, d) in groups.iter().zip(&other) {
                    assert_eq!(a == c, b == d, "{name}, ao contrário");
                }
            }
        }
    }
}
