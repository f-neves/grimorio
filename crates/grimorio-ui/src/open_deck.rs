//! Os decks abertos na memória da página, e as gravações sobre as cartas deles.

use std::{collections::HashSet, rc::Rc, sync::Arc};

use grimorio_core::{
    deck_import::CardZone,
    decks::{
        CardsWritten, Deck, DeckCard, DeckCardId, DeckChange, DeckId, DeckStore, DeckSummary,
        DeckWritten, edit_lines,
    },
    storage::Reply,
};
use leptos::prelude::*;

use crate::{
    Notices,
    deck_list::DeckList,
    over_limit::OverLimitNotice,
    writes::{Change, Mark, Missing, Settled, Write, Writes, landed_by, one},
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

#[derive(Clone, Copy)]
pub(crate) struct OpenDeck {
    id: StoredValue<DeckId>,
    store: StoredValue<Rc<dyn DeckStore>, LocalStorage>,
    writes: Writes<Deck>,
    list: DeckList,
    over_limit: OverLimitNotice,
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
        }
    }

    /// O deck, como está no banco e com as gravações pendentes.
    pub(crate) fn known(self) -> Memo<Option<Deck>> {
        self.writes.known()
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

    /// Zero tira a carta do deck.
    pub(crate) fn set_quantity(self, card: DeckCardId, quantity: u32, warns: bool) {
        let ids = vec![card.clone()];
        self.write_cards(
            "Não consegui mudar a quantidade",
            ids,
            warns,
            move |card| card.quantity = quantity,
            move |store| store.set_quantity(card.clone(), quantity),
        );
    }

    pub(crate) fn move_cards(self, cards: Vec<DeckCardId>, zone: CardZone) {
        self.write_cards(
            "Não consegui mover",
            cards.clone(),
            true,
            move |card| card.zone = zone,
            move |store| store.move_cards(cards.clone(), zone),
        );
    }

    pub(crate) fn set_proxy(self, cards: Vec<DeckCardId>, proxy: bool) {
        self.write_cards(
            "Não consegui mudar a marca de proxy",
            cards.clone(),
            false,
            move |card| card.proxy = proxy,
            move |store| store.set_proxy(cards.clone(), proxy),
        );
    }

    pub(crate) fn remove(self, cards: Vec<DeckCardId>) {
        self.write_cards(
            "Não consegui remover",
            cards.clone(),
            false,
            |card| card.quantity = 0,
            move |store| store.remove_cards(cards.clone()),
        );
    }

    pub(crate) fn clear(self) {
        let ids = self.known().with_untracked(|deck| {
            let cards = deck.iter().flat_map(|deck| &deck.cards);
            cards.map(|card| card.id.clone()).collect()
        });
        let id = self.id.get_value();
        self.write_cards(
            "Não consegui esvaziar o deck",
            ids,
            false,
            |card| card.quantity = 0,
            move |store| store.clear(id.clone()),
        );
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
        shown: impl Fn(&mut DeckCard) + Send + Sync + 'static,
        call: impl Fn(&dyn DeckStore) -> Reply<CardsWritten> + Send + Sync + 'static,
    ) {
        if ids.is_empty() {
            return;
        }
        let only = ids.first().filter(|_| ids.len() == 1);
        let only = only.and_then(|id| untrack(|| self.card(id, StoredValue::new(0))));
        // Também a linha em que outra se junta: repetir uma gravação antiga dela
        // perderia as cópias que chegaram.
        let mut targets: HashSet<_> = ids.iter().map(|id| id.0.clone()).collect();
        self.known().with_untracked(|deck| {
            let before = deck.as_ref().map_or(&[][..], |deck| &deck.cards);
            let mut after = before.to_vec();
            edit_lines(&mut after, &ids, &shown);
            // Quem fica está na mesma ordem de antes.
            let mut before = before.iter();
            for card in after {
                let old = before.find(|old| old.id == card.id);
                if old.is_some_and(|old| old.quantity != card.quantity) {
                    targets.insert(card.id.0);
                }
            }
        });
        let deck = self.name();
        let name = only.map_or_else(|| deck.clone(), |card| format!("{} · {deck}", card.name));
        let preview: Change<Deck> = Arc::new(move |deck| {
            edit_lines(&mut deck.cards, &ids, &shown);
        });
        self.writes.push(Write {
            title,
            name,
            targets: Arc::new(targets),
            mark: Mark::Saving,
            landed: landed_by(preview.clone()),
            // Mover pode ter juntado a carta a outra: pedir de novo não a acharia.
            needs_answer: false,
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
