//! A lista de decks na memória da página, e as gravações sobre ela.

use std::{rc::Rc, sync::Arc};

use grimorio_core::{
    decks::{DeckChange, DeckId, DeckStore, DeckSummary, DeckWritten, OverLimit},
    storage::{Reply, StoreError},
};
use leptos::{prelude::*, task::spawn_local};

use crate::failure::Failure;

type Call<T> = Arc<dyn Fn(&dyn DeckStore) -> Reply<T> + Send + Sync>;
/// Não é `Callback`, que some junto com a tela em que nasceu.
type Done<T> = Arc<dyn Fn(T) + Send + Sync>;

/// A lista de decks. Vive com o aplicativo, e não com a tela: voltar de um deck
/// mostra a lista na hora, enquanto a leitura nova não chega.
#[derive(Clone, Copy)]
pub(crate) struct DeckList {
    store: StoredValue<Rc<dyn DeckStore>, LocalStorage>,
    /// `None` antes da primeira resposta.
    decks: RwSignal<Option<Result<Vec<DeckSummary>, StoreError>>>,
    /// Quantas gravações já foram pedidas. O banco atende na ordem dos pedidos:
    /// leitura pedida antes de uma gravação chega velha.
    writes: StoredValue<u32>,
    failure: Failure,
}

impl DeckList {
    pub(crate) fn new(store: Rc<dyn DeckStore>, failure: Failure) -> Self {
        Self {
            store: StoredValue::new_local(store),
            decks: RwSignal::new(None),
            writes: StoredValue::new(0),
            failure,
        }
    }

    /// O que a última leitura trouxe, com as gravações desde então.
    pub(crate) fn state(self) -> ReadSignal<Option<Result<Vec<DeckSummary>, StoreError>>> {
        self.decks.read_only()
    }

    /// Um deck da lista.
    pub(crate) fn find(self, id: &DeckId) -> Option<DeckSummary> {
        self.decks.with(|decks| {
            let mut decks = decks.as_ref()?.as_ref().ok()?.iter();
            decks.find(|deck| deck.id == *id).cloned()
        })
    }

    /// Lê a lista de novo. Depois de um erro, mostra que está lendo.
    pub(crate) fn load(self) {
        if self
            .decks
            .with_untracked(|decks| matches!(decks, Some(Err(_))))
        {
            self.decks.set(None);
        }
        spawn_local(async move {
            loop {
                let writes = self.writes.get_value();
                let reply = self.store.with_value(|store| store.list()).await;
                if self.writes.get_value() == writes {
                    self.decks.set(Some(reply));
                    break;
                }
            }
        });
    }

    /// Cria um deck sem formato e entrega o que nasceu.
    pub(crate) fn create(self, name: String, created: Callback<DeckSummary>) {
        let call = move |store: &dyn DeckStore| store.create(name.clone(), None);
        let done = move |deck: DeckSummary| {
            self.change(|decks| decks.insert(0, deck.clone()));
            let _ = created.try_run(deck);
        };
        self.write("Não consegui criar o deck", Arc::new(call), Arc::new(done));
    }

    pub(crate) fn rename(self, id: DeckId, name: String) {
        let title = "Não consegui renomear o deck";
        self.update(title, id, DeckChange::Name(name), |_: Vec<OverLimit>| {});
    }

    /// `over_limit` recebe as cartas que passam do limite do formato novo.
    pub(crate) fn set_format(
        self,
        id: DeckId,
        format: Option<String>,
        over_limit: Callback<Vec<OverLimit>>,
    ) {
        let title = "Não consegui mudar o formato";
        let done = move |over| {
            // A tela pode já ter saído.
            let _ = over_limit.try_run(over);
        };
        self.update(title, id, DeckChange::Format(format), done);
    }

    /// Põe o deck na posição `to`. A lista muda antes de o banco responder.
    pub(crate) fn move_to(self, id: &DeckId, to: usize) {
        self.change(|decks| {
            if let Some(from) = decks.iter().position(|deck| deck.id == *id) {
                let deck = decks.remove(from);
                decks.insert(to.min(decks.len()), deck);
            }
        });
        let order: Vec<DeckId> = self.decks.with_untracked(|decks| {
            let decks = decks.iter().flatten().flatten();
            decks.map(|deck| deck.id.clone()).collect()
        });
        let call = move |store: &dyn DeckStore| store.reorder(order.clone());
        let done = move |()| self.load();
        self.write("Não consegui mudar a ordem", Arc::new(call), Arc::new(done));
    }

    pub(crate) fn delete(self, id: DeckId, deleted: Callback<()>) {
        let gone = id.clone();
        let call = move |store: &dyn DeckStore| store.delete(id.clone());
        let done = move |()| {
            self.change(|decks| decks.retain(|deck| deck.id != gone));
            let _ = deleted.try_run(());
        };
        self.write(
            "Não consegui excluir o deck",
            Arc::new(call),
            Arc::new(done),
        );
    }

    fn update(
        self,
        title: &'static str,
        id: DeckId,
        change: DeckChange,
        done: impl Fn(Vec<OverLimit>) + Send + Sync + 'static,
    ) {
        let call = move |store: &dyn DeckStore| store.update(id.clone(), change.clone());
        let done = move |written: DeckWritten| {
            self.change(|decks| {
                if let Some(deck) = decks.iter_mut().find(|deck| deck.id == written.deck.id) {
                    *deck = written.deck;
                }
            });
            done(written.over_limit);
        };
        self.write(title, Arc::new(call), Arc::new(done));
    }

    /// Grava. Se falhar, a lista volta ao que está no banco e a pessoa fica sabendo.
    fn write<T: 'static>(self, title: &'static str, call: Call<T>, done: Done<T>) {
        self.writes.update_value(|writes| *writes += 1);
        spawn_local(async move {
            let reply = self.store.with_value(|store| call(&**store)).await;
            match reply {
                Ok(value) => done(value),
                Err(error) => {
                    self.load();
                    let retry = move || self.write(title, call.clone(), done.clone());
                    self.failure.report(title, &error, Arc::new(retry));
                }
            }
        });
    }

    fn change(self, change: impl FnOnce(&mut Vec<DeckSummary>)) {
        self.decks.update(|decks| {
            if let Some(Ok(decks)) = decks {
                change(decks);
            }
        });
    }
}
