//! A lista de decks na memória da página, e as gravações sobre ela.

use std::{rc::Rc, sync::Arc};

use grimorio_core::{
    decks::{DeckChange, DeckId, DeckStore, DeckSummary, DeckWritten},
    storage::Reply,
};
use leptos::prelude::*;

use crate::{
    Notices,
    over_limit::OverLimitNotice,
    writes::{Ask, Change, Mark, Missing, Settled, Write, Writes, landed_by, one},
};

type Decks = Vec<DeckSummary>;

/// A lista de decks. Vive com o aplicativo, e não com a tela: voltar de um deck
/// mostra a lista na hora, enquanto a leitura nova não chega.
#[derive(Clone, Copy)]
pub(crate) struct DeckList {
    store: StoredValue<Rc<dyn DeckStore>, LocalStorage>,
    writes: Writes<Decks>,
    /// Quantos decks já foram pedidos, para dar um nome provisório a cada um.
    created: StoredValue<u32>,
    over_limit: OverLimitNotice,
}

impl DeckList {
    pub(crate) fn new(store: Rc<dyn DeckStore>, notices: &Notices) -> Self {
        let store = StoredValue::new_local(store);
        Self {
            store,
            writes: Writes::new(move || store.with_value(|store| store.list()), notices),
            created: StoredValue::new(0),
            over_limit: notices.over_limit,
        }
    }

    /// Os decks, como estão no banco e com as gravações pendentes.
    pub(crate) fn decks(self) -> Memo<Option<Decks>> {
        self.writes.known()
    }

    /// Por que não há lista para mostrar.
    pub(crate) fn missing(self) -> Option<Missing> {
        self.writes.missing()
    }

    /// Um deck da lista.
    pub(crate) fn find(self, id: &DeckId) -> Option<DeckSummary> {
        self.decks().with(|decks| {
            let mut decks = decks.as_ref()?.iter();
            decks.find(|deck| deck.id == *id).cloned()
        })
    }

    fn name_of(self, id: &DeckId) -> String {
        untrack(|| self.find(id)).map_or_default(|deck| deck.name)
    }

    /// Falta gravar alguma coisa, ou saber se foi gravada?
    pub(crate) fn is_writing(self) -> bool {
        self.writes.is_writing()
    }

    /// O que falta gravar deste deck.
    pub(crate) fn mark(self, id: &DeckId) -> Option<Mark> {
        self.writes.mark(&id.0)
    }

    /// O banco caiu no meio de uma gravação deste deck, e falta saber se ela entrou.
    pub(crate) fn is_doubtful(self, id: &DeckId) -> bool {
        self.writes.is_doubtful(&id.0)
    }

    /// Atualiza um deck que a tela dele gravou.
    pub(crate) fn amend(self, deck: DeckSummary) {
        self.writes.amend(move |decks| {
            if let Some(old) = decks.iter_mut().find(|old| old.id == deck.id) {
                *old = deck;
            }
        });
    }

    /// Lê de novo se alguma tela já leu.
    pub(crate) fn reread(self) {
        self.writes.reread();
    }

    /// Lê a lista de novo.
    pub(crate) fn load(self) {
        self.writes.load();
    }

    /// Cria um deck sem formato e entrega o que nasceu.
    pub(crate) fn create(self, name: String, created: Callback<DeckSummary>) {
        let wanted = name.clone();
        self.created.update_value(|created| *created += 1);
        let shown = DeckSummary {
            id: DeckId(format!("criando-{}", self.created.get_value())),
            name: name.clone(),
            format: None,
            is_virtual: false,
            cover: None,
            commander: None,
            card_count: 0,
            colors: Vec::new(),
        };
        self.writes.push(Write {
            title: "Não consegui criar o deck",
            name: name.clone(),
            targets: one(&shown.id.0),
            mark: Mark::Creating,
            // Com o mesmo nome e que não se conhecia: é ele.
            landed: Arc::new(move |before: &Decks, now: &Decks| {
                let mut same = now.iter().filter(|deck| deck.name == wanted);
                Some(same.any(|deck| before.iter().all(|old| old.id != deck.id)))
            }),
            needs_answer: false,
            recovered: None,
            fate: None,
            preview: Arc::new(move |decks: &mut Decks| decks.insert(0, shown.clone())),
            send: self.ask(
                move |store, _| store.create(name.clone(), None),
                move |deck: DeckSummary| {
                    let new = deck.clone();
                    Settled {
                        change: Box::new(move |decks| {
                            decks.retain(|deck| deck.id != new.id);
                            decks.insert(0, new);
                        }),
                        // A tela pode já ter saído.
                        then: Box::new(move || {
                            let _ = created.try_run(deck);
                        }),
                    }
                },
            ),
        });
    }

    pub(crate) fn rename(self, id: DeckId, name: String) {
        let shown = name.clone();
        self.update(
            "Não consegui renomear o deck",
            id,
            DeckChange::Name(name),
            move |deck| deck.name.clone_from(&shown),
        );
    }

    /// As cartas que passam do limite do formato novo aparecem num aviso.
    pub(crate) fn set_format(self, id: DeckId, format: Option<String>) {
        let shown = format.clone();
        self.update(
            "Não consegui mudar o formato",
            id,
            DeckChange::Format(format),
            move |deck| deck.format.clone_from(&shown),
        );
    }

    /// Põe o deck na posição `to`.
    pub(crate) fn move_to(self, id: &DeckId, to: usize) {
        let rest: Vec<DeckId> = self.decks().with_untracked(|decks| {
            let decks = decks.iter().flatten();
            let ids = decks.map(|deck| &deck.id);
            ids.filter(|other| *other != id).cloned().collect()
        });
        let place = Place {
            after: to.checked_sub(1).and_then(|at| rest.get(at).cloned()),
            before: rest.get(to).cloned(),
            index: to,
        };
        let moved = id.clone();
        let preview: Change<Decks> = Arc::new(move |decks| place.put(decks, &moved));
        let settled = preview.clone();
        self.writes.push(Write {
            title: "Não consegui mudar a ordem",
            name: self.name_of(id),
            targets: one(&id.0),
            mark: Mark::Saving,
            landed: landed_by(preview.clone()),
            needs_answer: false,
            recovered: None,
            fate: None,
            preview,
            send: self.ask(
                |store, decks| store.reorder(decks.iter().map(|deck| deck.id.clone()).collect()),
                move |()| {
                    let settled = settled.clone();
                    Settled {
                        change: Box::new(move |decks| settled(decks)),
                        then: Box::new(|| {}),
                    }
                },
            ),
        });
    }

    /// Exclui. O deck fica na tela, marcado, até o banco responder.
    pub(crate) fn delete(self, id: DeckId, deleted: Callback<DeckId>) {
        let (gone, wanted) = (id.clone(), id.clone());
        self.writes.push(Write {
            title: "Não consegui excluir o deck",
            name: self.name_of(&id),
            targets: one(&id.0),
            mark: Mark::Deleting,
            landed: Arc::new(move |_, now| Some(now.iter().all(|deck| deck.id != wanted))),
            needs_answer: false,
            recovered: None,
            fate: None,
            preview: Arc::new(|_| {}),
            send: self.ask(
                move |store, _| store.delete(id.clone()),
                move |()| {
                    let (id, gone) = (gone.clone(), gone.clone());
                    Settled {
                        change: Box::new(move |decks| decks.retain(|deck| deck.id != id)),
                        then: Box::new(move || {
                            let _ = deleted.try_run(gone);
                        }),
                    }
                },
            ),
        });
    }

    fn update(
        self,
        title: &'static str,
        id: DeckId,
        change: DeckChange,
        shown: impl Fn(&mut DeckSummary) + Send + Sync + 'static,
    ) {
        let target = id.clone();
        let preview: Change<Decks> = Arc::new(move |decks| {
            if let Some(deck) = decks.iter_mut().find(|deck| deck.id == target) {
                shown(deck);
            }
        });
        self.writes.push(Write {
            title,
            name: self.name_of(&id),
            targets: one(&id.0),
            mark: Mark::Saving,
            landed: landed_by(preview.clone()),
            // As cartas acima do limite vêm na resposta.
            needs_answer: matches!(change, DeckChange::Format(_)),
            recovered: None,
            fate: None,
            preview,
            send: self.ask(
                move |store, _| store.update(id.clone(), change.clone()),
                move |written: DeckWritten| {
                    let DeckWritten { deck, over_limit } = written;
                    let name = deck.name.clone();
                    Settled {
                        change: Box::new(move |decks| {
                            if let Some(old) = decks.iter_mut().find(|old| old.id == deck.id) {
                                *old = deck;
                            }
                        }),
                        then: Box::new(move || {
                            self.over_limit.report(name, over_limit, Vec::new(), false);
                        }),
                    }
                },
            ),
        });
    }

    /// Junta o pedido ao banco e o que fazer com a resposta.
    fn ask<T: 'static>(
        self,
        call: impl Fn(&dyn DeckStore, &Decks) -> Reply<T> + Send + Sync + 'static,
        settle: impl Fn(T) -> Settled<Decks> + Clone + Send + Sync + 'static,
    ) -> Ask<Decks> {
        Arc::new(move |decks| {
            let reply = self.store.with_value(|store| call(&**store, decks));
            let settle = settle.clone();
            Box::pin(async move { reply.await.map(settle) })
        })
    }
}

/// Um lugar na lista, dito pelos vizinhos: um deck criado ou excluído enquanto a
/// mudança espera não a desvia.
struct Place {
    after: Option<DeckId>,
    before: Option<DeckId>,
    /// Vale quando nenhum dos vizinhos está mais lá.
    index: usize,
}

impl Place {
    fn put(&self, decks: &mut Decks, id: &DeckId) {
        let Some(from) = decks.iter().position(|deck| deck.id == *id) else {
            return;
        };
        let deck = decks.remove(from);
        let find =
            |id: &Option<DeckId>| decks.iter().position(|deck| Some(&deck.id) == id.as_ref());
        let after = find(&self.after).map(|at| at + 1);
        let at = after.or_else(|| find(&self.before));
        decks.insert(at.unwrap_or(self.index).min(decks.len()), deck);
    }
}

#[cfg(test)]
mod tests {
    use super::{DeckId, DeckSummary, Place};

    fn decks(ids: &[&str]) -> Vec<DeckSummary> {
        let deck = |id: &&str| DeckSummary {
            id: DeckId((*id).to_owned()),
            name: String::new(),
            format: None,
            is_virtual: false,
            cover: None,
            commander: None,
            card_count: 0,
            colors: Vec::new(),
        };
        ids.iter().map(deck).collect()
    }

    fn put(ids: &[&str], moved: &str, after: Option<&str>, before: Option<&str>) -> String {
        let id = |id: &str| DeckId(id.to_owned());
        let place = Place {
            after: after.map(id),
            before: before.map(id),
            index: 1,
        };
        let mut decks = decks(ids);
        place.put(&mut decks, &id(moved));
        decks.iter().map(|deck| &*deck.id.0).collect()
    }

    #[test]
    fn place_follows_the_neighbours() {
        assert_eq!(put(&["a", "b", "c"], "a", Some("b"), Some("c")), "bac");
        // Entrou um deck no começo: continua entre os mesmos dois.
        assert_eq!(
            put(&["n", "a", "b", "c"], "a", Some("b"), Some("c")),
            "nbac"
        );
        // O vizinho de cima saiu, ou era um deck que não chegou a ser criado.
        assert_eq!(put(&["a", "b", "c"], "c", Some("x"), Some("a")), "cab");
        assert_eq!(put(&["a", "b"], "a", Some("x"), None), "ba");
        assert_eq!(put(&["a", "b"], "x", None, Some("a")), "ab");
    }
}
