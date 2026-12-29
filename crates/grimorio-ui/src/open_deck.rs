//! Os decks abertos na memória da página, e as gravações sobre as cartas deles.

use std::{collections::HashSet, rc::Rc, sync::Arc};

use grimorio_core::{
    deck_import::CardZone,
    deck_limit::CopyRule,
    decks::{
        CardsWritten, Deck, DeckCard, DeckCardId, DeckChange, DeckId, DeckStore, DeckSummary,
        DeckWritten, NewDeckCard, NewLine, add_lines, edit_lines, line_key,
    },
    storage::Reply,
};
use leptos::prelude::*;

use crate::{
    Notices,
    deck_list::DeckList,
    over_limit::OverLimitNotice,
    writes::{Change, Fate, Mark, Missing, Settled, Write, Writes, landed_by, one},
};

/// Os decks abertos. Vivem com o aplicativo: uma gravação pode responder depois que
/// a pessoa saiu da tela.
#[derive(Clone, Copy)]
pub(crate) struct OpenDecks(StoredValue<Shared, LocalStorage>);

struct Shared {
    store: StoredValue<Rc<dyn DeckStore>, LocalStorage>,
    list: DeckList,
    notices: Notices,
    /// O dono dos sinais do aplicativo. Os de cada deck são filhos dele.
    owner: Owner,
    /// Do mais antigo para o último aberto.
    open: Vec<(Owner, OpenDeck)>,
}

impl OpenDecks {
    /// Tem de rodar onde vive o aplicativo inteiro.
    pub(crate) fn new(store: Rc<dyn DeckStore>, list: DeckList, notices: &Notices) -> Self {
        Self(StoredValue::new_local(Shared {
            store: StoredValue::new_local(store),
            list,
            notices: *notices,
            owner: Owner::current().unwrap_or_default(),
            open: Vec::new(),
        }))
    }

    /// Lê de novo os que estão na memória.
    pub(crate) fn reread(self) {
        let open: Vec<_> = self
            .0
            .with_value(|shared| shared.open.iter().map(|(_, deck)| *deck).collect());
        for deck in open {
            deck.writes.reread();
        }
    }

    /// Falta gravar algo, em qualquer deck ou na lista deles? Recarregar agora o perderia.
    pub(crate) fn is_writing(self) -> bool {
        self.0.with_value(|shared| {
            let mut open = shared.open.iter();
            shared.list.is_writing() || open.any(|(_, deck)| deck.is_writing())
        })
    }

    /// O deck, já aberto antes ou não. O que ficou na memória aparece na hora.
    pub(crate) fn open(self, id: &DeckId) -> OpenDeck {
        let is_this = |deck: &OpenDeck| deck.id.with_value(|open| open == id);
        let found = self.0.with_value(|shared| {
            let mut open = shared.open.iter().map(|(_, deck)| *deck);
            open.find(is_this)
        });
        found.unwrap_or_else(|| {
            let (owner, deck) = self.0.with_value(|shared| {
                let owner = shared.owner.child();
                let deck = owner.with(|| OpenDeck::new(shared, id.clone()));
                (owner, deck)
            });
            self.0.update_value(|shared| {
                // O último ainda pode estar na tela, e quem grava precisa terminar.
                let last = shared.open.pop();
                shared.open.retain(|(_, deck)| deck.writes.is_busy());
                shared.open.extend(last);
                shared.open.push((owner, deck));
            });
            deck
        })
    }
}

/// Começo do id da carta que ainda não existe no banco.
const NEW: &str = "nova-";

/// Uma carta que se pediu para pôr.
#[derive(Clone)]
pub(crate) struct Added {
    pub(crate) fate: ArcRwSignal<Fate>,
    /// Com quantas a linha ficou, pela resposta do banco.
    pub(crate) total: ArcRwSignal<Option<u32>>,
}

/// Uma lista que se pediu para gravar.
#[derive(Clone)]
pub(crate) struct Imported {
    pub(crate) fate: ArcRwSignal<Fate>,
    /// Com quantas cartas o deck ficou, pela resposta do banco.
    pub(crate) total: ArcRwSignal<Option<u64>>,
}

impl Imported {
    fn new() -> Self {
        Self {
            fate: ArcRwSignal::new(Fate::Waiting),
            total: ArcRwSignal::new(None),
        }
    }

    /// O banco respondeu.
    fn answered(&self, written: &CardsWritten) {
        self.total
            .set(written.decks.first().map(|deck| deck.card_count));
    }
}

#[derive(Clone, Copy)]
pub(crate) struct OpenDeck {
    id: StoredValue<DeckId>,
    store: StoredValue<Rc<dyn DeckStore>, LocalStorage>,
    writes: Writes<Deck>,
    list: DeckList,
    over_limit: OverLimitNotice,
    /// Quantas cartas já se pediu para pôr.
    added: StoredValue<u32>,
}

impl OpenDeck {
    fn new(shared: &Shared, id: DeckId) -> Self {
        let (store, deck) = (shared.store, id.clone());
        let read = move || store.with_value(|store| store.read(deck.clone()));
        Self {
            id: StoredValue::new(id),
            store,
            writes: Writes::new(read, &shared.notices),
            list: shared.list,
            over_limit: shared.notices.over_limit,
            added: StoredValue::new(0),
        }
    }

    /// O deck, como está no banco e com as gravações pendentes.
    pub(crate) fn known(self) -> Memo<Option<Deck>> {
        self.writes.known()
    }

    /// A lista que não entrou mudou: repetir a gravação dela poria a antiga.
    pub(crate) fn drop_retry(self, imported: &Imported) {
        self.writes.drop_retry(&imported.fate);
    }

    /// Por que não há deck para mostrar.
    pub(crate) fn missing(self) -> Option<Missing> {
        self.writes.missing()
    }

    /// O deck, como a lista o conhece enquanto as cartas não chegam. O nome e o
    /// formato são sempre os da lista, que é quem os muda.
    pub(crate) fn summary(self) -> Option<DeckSummary> {
        let listed = self.id.with_value(|id| self.list.find(id));
        let read = self
            .known()
            .with(|deck| Some(deck.as_ref()?.summary.clone()));
        match (read, listed) {
            (Some(read), Some(listed)) => Some(DeckSummary {
                name: listed.name,
                format: listed.format,
                ..read
            }),
            (read, listed) => read.or(listed),
        }
    }

    /// Uma carta. `at` é onde ela estava da última vez, e quase sempre ainda está.
    pub(crate) fn card(self, id: &DeckCardId, at: StoredValue<usize>) -> Option<DeckCard> {
        self.known().with(|deck| {
            let cards = &deck.as_ref()?.cards;
            let same = cards.get(at.get_value()).filter(|card| card.id == *id);
            same.or_else(|| {
                let found = cards.iter().position(|card| card.id == *id)?;
                at.set_value(found);
                cards.get(found)
            })
            .cloned()
        })
    }

    /// O banco caiu no meio de uma gravação desta carta, e falta saber se ela entrou?
    pub(crate) fn is_doubtful(self, card: &DeckCardId) -> bool {
        self.writes.is_doubtful(&card.0)
    }

    fn name(self) -> String {
        untrack(|| self.summary()).map_or_default(|deck| deck.name)
    }

    /// Falta gravar algo desta carta?
    pub(crate) fn is_saving(self, card: &DeckCardId) -> bool {
        self.writes.mark(&card.0).is_some()
    }

    /// Falta gravar algo do deck?
    pub(crate) fn is_writing(self) -> bool {
        self.writes.is_writing()
    }

    /// Lê o deck de novo.
    pub(crate) fn load(self) {
        self.writes.load();
    }

    /// A carta está na tela, mas o banco ainda não respondeu com o id dela?
    pub(crate) fn is_new(card: &DeckCardId) -> bool {
        card.0.starts_with(NEW)
    }

    /// O id de uma carta até o banco responder. Traz o do deck: dois decks abertos
    /// podem ter cada um a sua primeira carta nova.
    fn new_id(self) -> DeckCardId {
        self.added.update_value(|added| *added += 1);
        let deck = self.id.get_value();
        DeckCardId(format!("{NEW}{}-{}", deck.0, self.added.get_value()))
    }

    /// O que a linha leva, se for nova, até o banco responder.
    fn new_line(self) -> NewLine {
        NewLine {
            id: self.new_id(),
            deck_id: self.id.get_value(),
            // A mais nova de todas, até o banco dizer a hora.
            added_at: i64::MAX,
        }
    }

    /// Os alvos de somar estas cartas ao que a tela mostra agora.
    fn targets_of(self, adds: &[(NewDeckCard, NewLine)]) -> HashSet<String> {
        let known = self.known();
        let (format, mut cards) = known.with_untracked(|deck| {
            let deck = deck.as_ref();
            deck.map_or_default(|deck| (deck.summary.format.clone(), deck.cards.clone()))
        });
        let touched = add_all(CopyRule::Format(format.as_deref()), &mut cards, adds);
        // A linha pode trocar de id quando o banco responder. A chave dela, não.
        let targets = touched.iter().map(|&at| &cards[at]);
        targets
            .flat_map(|card| [card.id.0.clone(), line_target(card)])
            .collect()
    }

    /// Põe uma carta.
    pub(crate) fn add_card(self, card: NewDeckCard) -> Added {
        let adds = [(card.clone(), self.new_line())];
        let targets = self.targets_of(&adds);
        let added = Added {
            fate: ArcRwSignal::new(Fate::Waiting),
            total: ArcRwSignal::new(None),
        };
        let total = added.total.clone();
        let id = self.id.get_value();
        let wanted = adds.clone();
        self.writes.push(Write {
            title: "Não consegui adicionar a carta",
            name: format!("{} · {}", card.name, self.name()),
            targets: Arc::new(targets),
            mark: Mark::Saving,
            landed: Arc::new(move |before: &Deck, now: &Deck| have_landed(before, now, &wanted)),
            needs_answer: false,
            fate: Some(added.fate.clone()),
            preview: Arc::new(move |deck| {
                add_all(
                    CopyRule::Format(deck.summary.format.as_deref()),
                    &mut deck.cards,
                    &adds,
                );
            }),
            send: Arc::new(move |_| {
                let call = |store: &Rc<dyn DeckStore>| store.add_card(id.clone(), card.clone());
                let reply = self.store.with_value(call);
                let total = total.clone();
                Box::pin(async move {
                    let written = reply.await?;
                    // Uma carta soma numa linha só.
                    total.set(written.changed.first().map(|card| card.quantity));
                    Ok(self.settle(written, true))
                })
            }),
        });
        added
    }

    /// Soma as cartas de uma lista ao deck, todas ou nenhuma.
    pub(crate) fn add_cards(self, cards: Vec<NewDeckCard>) -> Imported {
        let imported = Imported::new();
        let answer = imported.clone();
        let adds: Vec<_> = cards
            .iter()
            .map(|card| (card.clone(), self.new_line()))
            .collect();
        let targets = self.targets_of(&adds);
        let id = self.id.get_value();
        let wanted = adds.clone();
        self.writes.push(Write {
            title: "Não consegui somar a lista ao deck",
            name: self.name(),
            targets: Arc::new(targets),
            mark: Mark::Saving,
            landed: Arc::new(move |before: &Deck, now: &Deck| have_landed(before, now, &wanted)),
            needs_answer: false,
            fate: Some(imported.fate.clone()),
            preview: Arc::new(move |deck| {
                add_all(
                    CopyRule::Format(deck.summary.format.as_deref()),
                    &mut deck.cards,
                    &adds,
                );
            }),
            send: Arc::new(move |_| {
                let call = |store: &Rc<dyn DeckStore>| store.add_cards(id.clone(), cards.clone());
                let reply = self.store.with_value(call);
                let answer = answer.clone();
                Box::pin(async move {
                    let written = reply.await?;
                    answer.answered(&written);
                    Ok(self.settle(written, true))
                })
            }),
        });
        imported
    }

    /// Deixa as cartas da lista com a quantidade da lista. As outras ficam como estão.
    ///
    /// A tela só muda com a resposta: em que edição fica cada cópia é o banco que decide.
    pub(crate) fn replace_cards(self, cards: Vec<NewDeckCard>) -> Imported {
        let imported = Imported::new();
        let answer = imported.clone();
        // Pode mexer em qualquer linha do deck.
        let mut targets: HashSet<String> = self.known().with_untracked(|deck| {
            let cards = deck.iter().flat_map(|deck| &deck.cards);
            cards
                .flat_map(|card| [card.id.0.clone(), line_target(card)])
                .collect()
        });
        let adds: Vec<_> = cards
            .iter()
            .map(|card| (card.clone(), self.new_line()))
            .collect();
        targets.extend(self.targets_of(&adds));
        let id = self.id.get_value();
        self.writes.push(Write {
            title: "Não consegui trocar as quantidades pelas da lista",
            name: self.name(),
            targets: Arc::new(targets),
            mark: Mark::Saving,
            // Repetir não muda nada se já entrou, então vale oferecer.
            landed: Arc::new(|_, _| Some(false)),
            needs_answer: false,
            fate: Some(imported.fate.clone()),
            preview: Arc::new(|_| {}),
            send: Arc::new(move |_| {
                let call =
                    |store: &Rc<dyn DeckStore>| store.replace_cards(id.clone(), cards.clone());
                let reply = self.store.with_value(call);
                let answer = answer.clone();
                Box::pin(async move {
                    let written = reply.await?;
                    answer.answered(&written);
                    Ok(self.settle(written, true))
                })
            }),
        });
        imported
    }

    /// Zero tira a carta do deck.
    pub(crate) fn set_quantity(self, card: DeckCardId, quantity: u32, warns: bool) {
        let ids = vec![card.clone()];
        self.write_cards(
            "Não consegui mudar a quantidade",
            ids,
            warns,
            Cuts::ToTheLimit,
            move |card| card.quantity = quantity,
            move |store| store.set_quantity(card.clone(), quantity),
        );
    }

    pub(crate) fn move_cards(self, cards: Vec<DeckCardId>, zone: CardZone) {
        self.write_cards(
            "Não consegui mover",
            cards.clone(),
            true,
            Cuts::ToTheLimit,
            move |card| card.zone = zone,
            move |store| store.move_cards(cards.clone(), zone),
        );
    }

    pub(crate) fn set_proxy(self, cards: Vec<DeckCardId>, proxy: bool) {
        self.write_cards(
            "Não consegui mudar a marca de proxy",
            cards.clone(),
            false,
            Cuts::Nothing,
            move |card| card.proxy = proxy,
            move |store| store.set_proxy(cards.clone(), proxy),
        );
    }

    pub(crate) fn remove(self, cards: Vec<DeckCardId>) {
        self.write_cards(
            "Não consegui remover",
            cards.clone(),
            false,
            Cuts::Nothing,
            |card| card.quantity = 0,
            move |store| store.remove_cards(cards.clone()),
        );
    }

    pub(crate) fn clear(self) {
        let ids = self.known().with_untracked(|deck| {
            let cards = deck.iter().flat_map(|deck| &deck.cards);
            cards
                .flat_map(|card| [card.id.0.clone(), line_target(card)])
                .collect()
        });
        let targets: HashSet<_> = ids;
        if targets.is_empty() {
            return;
        }
        let id = self.id.get_value();
        self.writes.push(Write {
            title: "Não consegui esvaziar o deck",
            name: self.name(),
            targets: Arc::new(targets),
            mark: Mark::Saving,
            // Pelas cartas, e não pelos ids: a que ainda se grava vai trocar o seu.
            landed: Arc::new(|_, now: &Deck| Some(now.cards.is_empty())),
            needs_answer: false,
            fate: None,
            preview: Arc::new(|deck| deck.cards.clear()),
            send: Arc::new(move |_| {
                let reply = self.store.with_value(|store| store.clear(id.clone()));
                Box::pin(async move { reply.await.map(|written| self.settle(written, false)) })
            }),
        });
    }

    pub(crate) fn set_virtual(self, is_virtual: bool) {
        self.update(
            "Não consegui mudar a marca de virtual",
            DeckChange::Virtual(is_virtual),
            move |deck| deck.is_virtual = is_virtual,
        );
    }

    pub(crate) fn set_cover(self, printing: Option<String>) {
        let shown = printing.clone();
        self.update(
            "Não consegui mudar a capa",
            DeckChange::Cover(printing),
            move |deck| deck.cover.clone_from(&shown),
        );
    }

    fn update(
        self,
        title: &'static str,
        change: DeckChange,
        shown: impl Fn(&mut DeckSummary) + Send + Sync + 'static,
    ) {
        let id = self.id.get_value();
        let preview: Change<Deck> = Arc::new(move |deck| shown(&mut deck.summary));
        self.writes.push(Write {
            title,
            name: self.name(),
            targets: one(&id.0),
            mark: Mark::Saving,
            landed: landed_by(preview.clone()),
            needs_answer: false,
            fate: None,
            preview,
            send: Arc::new(move |_| {
                let call = |store: &Rc<dyn DeckStore>| store.update(id.clone(), change.clone());
                let reply = self.store.with_value(call);
                Box::pin(async move {
                    reply.await.map(|DeckWritten { deck, .. }| {
                        let listed = deck.clone();
                        Settled {
                            change: Box::new(move |open: &mut Deck| open.summary = deck),
                            then: Box::new(move || self.list.amend(listed)),
                        }
                    })
                })
            }),
        });
    }

    /// Muda as cartas citadas, e a tela já as mostra como o banco vai deixar.
    fn write_cards(
        self,
        title: &'static str,
        ids: Vec<DeckCardId>,
        warns: bool,
        cuts: Cuts,
        shown: impl Fn(&mut DeckCard) + Send + Sync + 'static,
        call: impl Fn(&dyn DeckStore) -> Reply<CardsWritten> + Send + Sync + 'static,
    ) {
        if ids.is_empty() {
            return;
        }
        let only = ids.first().filter(|_| ids.len() == 1);
        let only = only.and_then(|id| untrack(|| self.card(id, StoredValue::new(0))));
        // Também a linha em que outra se junta: repetir uma gravação antiga dela
        // perderia as cópias que chegaram. E a chave de cada linha, antes e depois: a
        // carta recém-posta troca de id.
        let mut targets: HashSet<_> = ids.iter().map(|id| id.0.clone()).collect();
        let mut lines = Vec::new();
        // A mesma a cada vez que a tela refaz a mudança.
        let part = self.new_id();
        let edit = move |deck: &mut Deck, ids: &[DeckCardId]| {
            let format = deck.summary.format.as_deref();
            let rule = match cuts {
                Cuts::ToTheLimit => CopyRule::Format(format),
                Cuts::Nothing => CopyRule::Ignored,
            };
            let mut parts = 0;
            let new_id = || {
                parts += 1;
                DeckCardId(format!("{}-{parts}", part.0))
            };
            edit_lines(rule, &mut deck.cards, ids, &shown, new_id);
        };
        self.known().with_untracked(|deck| {
            let before = deck.as_ref().map_or(&[][..], |deck| &deck.cards);
            let is_cited = |card: &&DeckCard| targets.contains(&card.id.0);
            lines.extend(before.iter().filter(is_cited).map(line_target));
            let mut after = deck.clone();
            if let Some(after) = &mut after {
                edit(after, &ids);
            }
            let after = after.map_or_default(|deck| deck.cards);
            // Quem fica está na mesma ordem de antes.
            let mut before = before.iter();
            for card in after {
                let old = before.find(|old| old.id == card.id);
                if old.is_some_and(|old| old.quantity != card.quantity)
                    || targets.contains(&card.id.0)
                {
                    lines.push(line_target(&card));
                    targets.insert(card.id.0);
                }
            }
        });
        targets.extend(lines);
        let deck = self.name();
        let name = only.map_or_else(|| deck.clone(), |card| format!("{} · {deck}", card.name));
        let preview: Change<Deck> = Arc::new(move |deck| {
            edit(deck, &ids);
        });
        self.writes.push(Write {
            title,
            name,
            targets: Arc::new(targets),
            mark: Mark::Saving,
            landed: landed_by(preview.clone()),
            // Mover pode ter juntado a carta a outra: pedir de novo não a acharia.
            needs_answer: false,
            fate: None,
            preview,
            send: Arc::new(move |_| {
                let reply = self.store.with_value(|store| call(&**store));
                Box::pin(async move { reply.await.map(|written| self.settle(written, warns)) })
            }),
        });
    }

    /// Leva ao que está gravado só o que a gravação mudou.
    fn settle(self, written: CardsWritten, warns: bool) -> Settled<Deck> {
        let CardsWritten {
            changed,
            removed,
            decks,
            over_limit,
            ..
        } = written;
        let summaries = decks.clone();
        Settled {
            change: Box::new(move |deck| {
                let id = deck.summary.id.clone();
                deck.cards.retain(|card| !removed.contains(&card.id));
                for new in changed.into_iter().filter(|card| card.deck_id == id) {
                    match deck.cards.iter_mut().find(|card| card.id == new.id) {
                        Some(card) => *card = new,
                        None => deck.cards.push(new),
                    }
                }
                if let Some(summary) = summaries.into_iter().find(|summary| summary.id == id) {
                    deck.summary = summary;
                }
            }),
            then: Box::new(move || {
                for deck in decks {
                    self.list.amend(deck);
                }
                if warns {
                    self.over_limit.report(self.name(), over_limit);
                }
            }),
        }
    }
}

/// A mudança passa pelo limite de cópias do formato? O banco corta as mesmas.
#[derive(Debug, Clone, Copy)]
enum Cuts {
    ToTheLimit,
    Nothing,
}

/// O alvo que diz a linha da carta, mesmo quando ela troca de id. O aviso de falha é um
/// só para todos os decks: sem o deck na chave, a mesma carta em outro o alcançaria.
fn line_target(card: &DeckCard) -> String {
    format!("{}:{}", card.deck_id.0, line_key(card))
}

/// Soma as cartas como o banco as soma, todas ou nenhuma. Devolve os lugares das linhas
/// que mudaram: nenhum, se uma soma não cabe.
fn add_all(
    rule: CopyRule<'_>,
    cards: &mut Vec<DeckCard>,
    adds: &[(NewDeckCard, NewLine)],
) -> HashSet<usize> {
    let adds = adds.iter().map(|(card, line)| (card, line.clone()));
    let added = add_lines(rule, cards, adds).unwrap_or_default();
    added.places.into_iter().flatten().collect()
}

/// As linhas destas cartas já têm as cópias que se pediu para somar? O banco grava todas
/// ou nenhuma: se só uma parte aparece, outra coisa mexeu nelas, e não dá para dizer.
fn have_landed(before: &Deck, now: &Deck, adds: &[(NewDeckCard, NewLine)]) -> Option<bool> {
    let mut after = before.cards.clone();
    let touched = add_all(
        CopyRule::Format(before.summary.format.as_deref()),
        &mut after,
        adds,
    );
    if touched.is_empty() {
        return Some(false);
    }
    let copies = |lines: &[DeckCard], key: &str| {
        let mut lines = lines.iter().filter(|line| line_key(line) == key);
        lines.next().map_or(0, |line| line.quantity)
    };
    let keys: HashSet<String> = touched.iter().map(|&at| line_key(&after[at])).collect();
    let has = |key: &String| copies(&now.cards, key) >= copies(&after, key);
    let has_none = |key: &String| copies(&now.cards, key) <= copies(&before.cards, key);
    if keys.iter().all(has) {
        Some(true)
    } else {
        keys.iter().all(has_none).then_some(false)
    }
}

#[cfg(all(test, target_arch = "wasm32"))]
mod browser_tests;

#[cfg(test)]
mod tests {
    use grimorio_core::{
        csv::CardFinish,
        deck_import::CardZone,
        decks::{
            Deck, DeckCard, DeckCardId, DeckId, DeckSummary, NewDeckCard, NewLine, NewPrinting,
            Printing,
        },
    };

    use super::{have_landed, line_target};

    fn card(quantity: u32, zone: CardZone) -> DeckCard {
        DeckCard {
            id: DeckCardId(format!("{quantity}-{zone:?}")),
            deck_id: DeckId("deck".to_owned()),
            zone,
            name: "Shock".to_owned(),
            quantity,
            finish: CardFinish::Nonfoil,
            proxy: false,
            oracle_id: Some("shock".to_owned()),
            printing_id: Some("shock-a".to_owned()),
            printing: None,
            added_at: 0,
            tags: Vec::new(),
        }
    }

    fn add(
        quantity: u32,
        zone: CardZone,
        edition: &str,
        choice: fn(Printing) -> NewPrinting,
    ) -> (NewDeckCard, NewLine) {
        let printing = Printing {
            id: format!("shock-{edition}"),
            oracle_id: "shock".to_owned(),
            set_code: edition.to_owned(),
            collector_number: "1".to_owned(),
            lang: "en".to_owned(),
            name: "Shock".to_owned(),
            printed_name: None,
            type_line: "Instant".to_owned(),
            oracle_text: String::new(),
            mana_cost: "{R}".to_owned(),
            mana_value: 1.0,
            colors: Vec::new(),
            color_identity: Vec::new(),
            layout: "normal".to_owned(),
            has_back: false,
        };
        let new = NewDeckCard {
            name: "Shock".to_owned(),
            zone,
            quantity,
            finish: CardFinish::Nonfoil,
            proxy: false,
            printing: Some(choice(printing)),
        };
        let line = NewLine {
            id: DeckCardId(format!("nova-{edition}-{zone:?}")),
            deck_id: DeckId("deck".to_owned()),
            added_at: i64::MAX,
        };
        (new, line)
    }

    fn deck(cards: Vec<DeckCard>) -> Deck {
        Deck {
            summary: DeckSummary {
                id: DeckId("deck".to_owned()),
                name: String::new(),
                format: None,
                is_virtual: false,
                cover: None,
                commander: None,
                card_count: 0,
                colors: Vec::new(),
            },
            cards,
        }
    }

    #[test]
    fn a_line_is_known_by_its_deck_and_not_by_its_id() {
        let new = card(1, CardZone::Main);
        let saved = DeckCard {
            id: DeckCardId("outro".to_owned()),
            quantity: 4,
            ..new.clone()
        };
        assert_eq!(line_target(&new), line_target(&saved));
        let elsewhere = DeckCard {
            deck_id: DeckId("outro".to_owned()),
            ..new.clone()
        };
        assert_ne!(line_target(&new), line_target(&elsewhere));
        assert_ne!(line_target(&new), line_target(&card(1, CardZone::Side)));
    }

    #[test]
    fn an_added_card_is_told_from_the_copies_that_were_there() {
        let new = [add(2, CardZone::Main, "a", NewPrinting::Asked)];
        let had = |quantity| deck(vec![card(quantity, CardZone::Main)]);
        let has_landed = |before: &Deck, now: &Deck| have_landed(before, now, &new);
        assert_eq!(has_landed(&deck(Vec::new()), &had(2)), Some(true));
        assert_eq!(has_landed(&had(1), &had(3)), Some(true));
        assert_eq!(has_landed(&had(1), &had(1)), Some(false));
        assert_eq!(has_landed(&had(2), &had(2)), Some(false));
        assert_eq!(
            has_landed(&deck(Vec::new()), &deck(Vec::new())),
            Some(false)
        );
        let elsewhere = deck(vec![card(2, CardZone::Side)]);
        assert_eq!(has_landed(&deck(Vec::new()), &elsewhere), Some(false));
    }

    #[test]
    fn a_list_half_there_is_not_known_to_have_landed() {
        let (main, side) = (card(2, CardZone::Main), card(1, CardZone::Side));
        let to_side = add(1, CardZone::Side, "a", NewPrinting::Asked);
        let list = [
            add(2, CardZone::Main, "a", NewPrinting::Asked),
            to_side.clone(),
        ];
        let empty = deck(Vec::new());
        let landed = |now: Vec<DeckCard>| have_landed(&empty, &deck(now), &list);
        assert_eq!(landed(vec![main.clone(), side.clone()]), Some(true));
        assert_eq!(landed(Vec::new()), Some(false));
        assert_eq!(landed(vec![main]), None);
        // A mesma linha duas vezes na lista soma as duas.
        let twice = [to_side.clone(), to_side];
        assert_eq!(have_landed(&empty, &deck(vec![side]), &twice), None);
    }

    #[test]
    fn a_suggested_edition_is_looked_for_in_the_line_that_took_it() {
        let had = |quantity| deck(vec![card(quantity, CardZone::Main)]);
        let new = [add(2, CardZone::Main, "b", NewPrinting::Suggested)];
        assert_eq!(have_landed(&had(1), &had(3), &new), Some(true));
        assert_eq!(have_landed(&had(1), &had(1), &new), Some(false));
        let asked = [add(2, CardZone::Main, "b", NewPrinting::Asked)];
        assert_eq!(have_landed(&had(1), &had(3), &asked), Some(false));
    }
}
