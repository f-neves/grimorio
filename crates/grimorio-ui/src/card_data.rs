//! As fichas que faltam às cartas que chegaram só com o id da impressão: imagem, tipo e
//! custo. Vêm da internet atrás de tudo o que a pessoa pede, e nada espera por elas.

use std::{cell::Cell, future::poll_fn, rc::Rc, task::Poll};

use grimorio_core::{decks::DeckStore, search::Progress, storage::Reply};
use leptos::{prelude::*, task::spawn_local};

use crate::{
    deck_code::{Changes, Code, CollectionCode, DeckCode},
    deck_list::DeckList,
    open_deck::OpenDecks,
};

#[derive(Clone, Copy)]
pub(crate) struct CardData {
    store: StoredValue<Rc<dyn DeckStore>, LocalStorage>,
    code: DeckCode,
    /// Há fichas a buscar assim que a busca de cartas chegar.
    is_wanted: RwSignal<bool>,
    /// Quem importa um arquivo pede as edições pela mesma fila: enquanto isso, estas esperam.
    is_held: RwSignal<bool>,
}

impl CardData {
    /// Tem de rodar onde vive o aplicativo inteiro.
    pub(crate) fn new(
        store: Rc<dyn DeckStore>,
        code: DeckCode,
        list: DeckList,
        open: OpenDecks,
        collection: CollectionCode,
    ) -> Self {
        let data = Self {
            store: StoredValue::new_local(store),
            code,
            is_wanted: RwSignal::new(false),
            is_held: RwSignal::new(false),
        };
        Effect::new(move || {
            if !data.is_wanted.get() || data.is_held.get() {
                return;
            }
            if let Code::Ready((_, cards)) = code.get() {
                data.is_wanted.set(false);
                spawn_local(async move {
                    let Changes {
                        arrived, fetching, ..
                    } = collection.changes;
                    let before = arrived.get_untracked();
                    let done = Cell::new(0);
                    let progress = move |now: Progress| {
                        if now.done > done.replace(now.done) {
                            arrived.update(|arrived| *arrived += 1);
                        }
                    };
                    fetching.update(|fetching| *fetching += 1);
                    // Cada lote já foi gravado: o que não veio agora fica para a próxima.
                    let mut fetch = cards.fetch_missing(Box::new(progress));
                    poll_fn(|context| {
                        // Largada, ela não perde o que já veio.
                        if data.is_held.get_untracked() {
                            return Poll::Ready(());
                        }
                        fetch.as_mut().poll(context).map(|_| ())
                    })
                    .await;
                    drop(fetch);
                    fetching.update(|fetching| *fetching -= 1);
                    if arrived.get_untracked() != before {
                        list.reread();
                        open.reread();
                        collection.reread_data();
                    }
                });
            }
        });
        // Na abertura, as que ficaram para trás. Só depois que o pedaço chega: a pergunta não
        // passa na frente do que a primeira tela pede ao banco.
        Effect::new(move |has_asked: Option<bool>| {
            let is_ready = matches!(code.get(), Code::Ready(_));
            if is_ready && has_asked != Some(true) {
                data.check();
            }
            has_asked == Some(true) || is_ready
        });
        data
    }

    /// Pergunta ao banco se falta alguma, e só então pede a busca de cartas.
    pub(crate) fn check(self) {
        spawn_local(async move {
            if matches!(self.lacks().await, Ok(true)) {
                self.fetch();
            }
        });
    }

    /// Larga a busca de agora, no próximo passo dela, e não começa outra até [`Self::release`].
    pub(crate) fn hold(self) {
        self.is_held.set(true);
    }

    pub(crate) fn release(self) {
        if self.is_held.get_untracked() {
            self.is_held.set(false);
            self.check();
        }
    }

    /// Falta alguma que valha pedir agora?
    pub(crate) fn lacks(self) -> Reply<bool> {
        self.store.with_value(|store| store.lacks_card_data())
    }

    /// Pede as que faltam.
    pub(crate) fn fetch(self) {
        self.code.load();
        self.is_wanted.set(true);
    }
}
