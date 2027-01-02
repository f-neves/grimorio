//! Escolher, na tela que diz como a importação ficou, a edição das cartas que entraram sem ela. A
//! escolha é a mesma da janela de editar, que mora no pedaço de mudar a coleção.
//!
//! As linhas do local só se leem no primeiro "Escolher", e de novo se o banco saiu desde então.

use std::{collections::BTreeMap, sync::Arc};

use grimorio_core::{
    collection::{
        CollectionCard, CollectionCardId, CsvCard, ImportId, ImportedLine, LocationId, Place,
    },
    csv::{CsvCards, CsvRow},
};
use leptos::prelude::*;

use super::{
    Found,
    act::opens_window,
    card_marks,
    card_work::{CardWork, Kind, finish_text},
    change::{Edits, Effects, Errand, Words},
    edition, mark_pieces, marks, ready,
};
use crate::{
    Notices,
    backup_text::count,
    collection_file::loose_line,
    collection_list::Cards,
    deck_code::Changes,
    dialogs::{Dialog, Placement},
    modal::Modal,
};

/// Uma linha da coleção que recebeu cartas do arquivo e está sem edição.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Loose {
    id: CollectionCardId,
    name: String,
    copies: u64,
    /// O que o arquivo diz delas, sem repetir.
    lines: Vec<String>,
    /// O que a separa de outra do mesmo nome.
    marks: Vec<&'static str>,
}

/// As que entraram sem edição, na ordem do arquivo. `rows` são as linhas de `cards`, na mesma ordem.
pub(super) fn loose<'a>(
    cards: &[CsvCard],
    entered: &[ImportedLine],
    rows: impl Iterator<Item = &'a CsvRow>,
    found: &CsvCards,
) -> Vec<Loose> {
    let mut versions = BTreeMap::new();
    for one in &found.versions {
        versions.insert(one.card, one);
    }
    let (mut at, mut names) = (BTreeMap::new(), BTreeMap::new());
    let mut cards_of = Vec::new();
    let mut all: Vec<Loose> = Vec::new();
    for (place, ((CsvCard { card, printing_id }, line), row)) in
        cards.iter().zip(entered).zip(rows).enumerate()
    {
        let ImportedLine::Added(id) = line else {
            continue;
        };
        if card.printing.is_some() || printing_id.is_some() {
            continue;
        }
        let at = *at.entry(&*id.0).or_insert_with(|| {
            *names.entry(&*card.name).or_insert(0_u32) += 1;
            cards_of.push(card);
            all.push(Loose {
                id: id.clone(),
                name: card.name.clone(),
                copies: 0,
                lines: Vec::new(),
                marks: Vec::new(),
            });
            all.len() - 1
        });
        let text = loose_line(row, versions.get(&place).copied());
        all[at].copies += u64::from(card.quantity);
        if !all[at].lines.contains(&text) {
            all[at].lines.push(text);
        }
    }
    for (line, card) in all.iter_mut().zip(cards_of) {
        let is = (card.proxy, card.for_trade);
        let is_twin = names.get(&*card.name).is_some_and(|count| *count > 1);
        line.marks = marks(card.finish, card.condition, is, is_twin);
    }
    all
}

#[derive(Clone, Copy)]
pub(super) struct Choice {
    edits: Edits,
    changes: Changes,
    notices: Notices,
    push: fn(Errand),
    /// Desenha a janela de editar.
    draw: fn(CardWork) -> AnyView,
    modal: Modal,
    target: RwSignal<Vec<CollectionCard>>,
    kind: RwSignal<Option<Kind>>,
    /// De que importação são as cartas, e de onde.
    import: StoredValue<Option<ImportId>>,
    place: StoredValue<Place>,
    /// [`Changes::lost`] quando elas se leram.
    read_at: RwSignal<Option<u32>>,
    /// E quando se tentou pela última vez com a janela aberta.
    tried_at: StoredValue<Option<u32>>,
    /// A linha que espera a leitura para abrir.
    opening: RwSignal<Option<CollectionCardId>>,
    /// O que se escolheu para cada uma: a que se junta a outra linha some da coleção.
    said: RwSignal<Vec<(CollectionCardId, String)>>,
}

impl Choice {
    pub(super) fn new(
        edits: Edits,
        changes: Changes,
        push: fn(Errand),
        draw: fn(CardWork) -> AnyView,
    ) -> Self {
        let choice = Self {
            edits,
            changes,
            notices: expect_context(),
            push,
            draw,
            modal: Modal::new(),
            target: RwSignal::new(Vec::new()),
            kind: RwSignal::new(None),
            import: StoredValue::new(None),
            place: StoredValue::new(Place::Unplaced),
            read_at: RwSignal::new(None),
            tried_at: StoredValue::new(None),
            opening: RwSignal::new(None),
            said: RwSignal::new(Vec::new()),
        };
        // O banco saiu e voltou com a janela aberta: o que ela mostra se lê de novo, uma vez.
        Effect::new(move || {
            let lost = Some(changes.lost.get());
            let is_old = choice.modal.is_open() && choice.read_at.get() != lost;
            if is_old && edits.is_free() && choice.tried_at.get_value() != lost {
                choice.tried_at.set_value(lost);
                let id = choice
                    .target
                    .with_untracked(|cards| Some(cards.first()?.id.clone()));
                if let Some(id) = id {
                    choice.look(id);
                }
            }
        });
        choice
    }

    /// Outra importação, ou nenhuma: o que se leu não vale mais.
    pub(super) fn restart(self, import: Option<ImportId>, place: Place) {
        self.import.set_value(import);
        self.place.set_value(place);
        self.read_at.set(None);
        self.tried_at.set_value(None);
        self.opening.set(None);
        self.said.set(Vec::new());
        self.edits.read.set(Found::Loading);
    }

    /// A barra ainda desfaz a importação inteira?
    pub(super) fn has_undo(self) -> bool {
        let done = self.edits.done.read();
        self.import.with_value(|import| {
            let (done, import) = (done.as_ref(), import.as_ref());
            done.zip(import)
                .is_some_and(|(done, import)| done.undoes(import))
        })
    }

    fn ask(self, id: &CollectionCardId) {
        let is_free = untrack(|| self.edits.is_free() && self.opening.read().is_none());
        if !is_free || untrack(|| self.modal.is_open()) {
            return;
        }
        if self.read_at.get_untracked() == Some(self.changes.lost.get_untracked()) {
            self.open(id);
        } else {
            self.look(id.clone());
        }
    }

    /// Lê as cartas do local, e então mostra esta.
    fn look(self, id: CollectionCardId) {
        self.opening.set(Some(id));
        let place = self.place.get_value();
        (self.push)(Errand {
            targets: Arc::default(),
            run: Box::new(move |bank| {
                Box::pin(async move {
                    let lost = bank.changes.lost.get_untracked();
                    // A ficha que chega no meio não muda linha nenhuma, e quem as muda é a fila.
                    let read = bank.store.cards(place).await;
                    // Fechou a janela, ou a tela.
                    let Some(Some(id)) = self.opening.try_get_untracked() else {
                        return Effects::Nothing;
                    };
                    self.opening.set(None);
                    match read {
                        Ok(read) => {
                            let cards = Arc::new(Cards::new(read.cards));
                            self.edits.read.set(Found::Ready(cards, None));
                            self.read_at.set(Some(lost));
                            self.open(&id);
                        }
                        Err(error) => {
                            // A escolha não valeria: a janela fecha, e a página diz por quê.
                            self.modal.close();
                            self.notices.failure.say(
                                "Não consegui ler a coleção",
                                String::new(),
                                Arc::default(),
                                self.notices.access.explain(&error),
                                None,
                                None,
                            );
                        }
                    }
                    Effects::Nothing
                })
            }),
        });
    }

    fn open(self, id: &CollectionCardId) {
        let card = {
            let read = self.edits.read.read_untracked();
            ready(&read).and_then(|cards| cards.find(&id.0).cloned())
        };
        // A que já tem edição, ou saiu, a linha da tela diz.
        let Some(card) = card.filter(|card| card.printing_id.is_none()) else {
            self.modal.close();
            return;
        };
        let is_open = untrack(|| self.modal.is_open());
        // A mesma não se troca: o que já se escolheu nela ficaria para trás.
        if !is_open
            || self
                .target
                .with_untracked(|cards| cards.first() != Some(&card))
        {
            self.target.set(vec![card]);
        }
        if !is_open {
            self.kind.set(Some(Kind::Edition));
            opens_window();
            self.modal.open();
        }
    }

    fn work(self) -> CardWork {
        let Self { edits, modal, .. } = self;
        CardWork {
            target: self.target,
            kind: self.kind,
            modal,
            read: edits.read,
            labels: RwSignal::new(Vec::new()),
            place: Callback::new(move |place: Option<LocationId>| {
                let shelves = edits.shelves.read();
                let mut all = ready(&shelves)?.locations.iter();
                let found = all.find(|one| Some(&one.id) == place.as_ref());
                found.map(|one| one.name.clone())
            }),
            can: Signal::derive(move || {
                let lost = self.changes.lost.get();
                edits.is_free() && self.read_at.get() == Some(lost)
            }),
            push: Callback::new(move |(change, name, words, was): (_, _, Words, _)| {
                let id = self
                    .target
                    .with_untracked(|cards| Some(cards.first()?.id.clone()));
                let now = words.done.rsplit_once(": ").map(|(_, now)| now.to_owned());
                modal.close_then(move || {
                    if let Some(said) = id.zip(now) {
                        self.said.update(|all| {
                            all.retain(|(id, _)| *id != said.0);
                            all.push(said);
                        });
                    }
                    edits.push_from(self.import.get_value(), change, name, words, was);
                });
            }),
        }
    }

    /// Ela ainda está sem edição? E o que dizer dela.
    fn state(self, line: &Loose) -> (bool, String) {
        let bare = |copies: u64| count(copies, "cópia sem edição", "cópias sem edição");
        let read = self.edits.read.read();
        let Some(cards) = ready(&read) else {
            return (true, bare(line.copies));
        };
        match cards.find(&line.id.0) {
            Some(card) if card.printing_id.is_none() => (true, bare(card.quantity.into())),
            Some(card) => {
                let finish = finish_text(card.finish);
                (false, format!("agora {}, {finish}", edition(card)))
            }
            None => {
                let said = self.said.read();
                let said = said.iter().find(|(id, _)| *id == line.id);
                let gone = || "não está mais entre as sem edição".to_owned();
                (false, said.map_or_else(gone, |(_, text)| text.clone()))
            }
        }
    }

    pub(super) fn row(self, line: Loose) -> AnyView {
        let texts = line.lines.iter().map(|text| {
            view! { <span class="card-name">{text.clone()}</span> }
        });
        let texts = texts.collect_view();
        let marks = line.marks.clone();
        let spoken: Vec<_> = std::iter::once(&*line.name)
            .chain(marks.iter().copied())
            .collect();
        let (id, name) = (line.id.clone(), spoken.join(", "));
        let marks = (!marks.is_empty())
            .then(|| view! { <span class="card-meta">{mark_pieces(marks)}</span> });
        let state = Memo::new(move |_| self.state(&line));
        let is_opening = {
            let id = id.clone();
            Memo::new(move |_| self.opening.read().as_ref() == Some(&id))
        };
        let label = move || match state.read().0 {
            _ if is_opening.get() => "Abrindo…",
            true => "Escolher",
            false => "Escolhida",
        };
        let can = move || state.read().0 && self.opening.read().is_none() && self.edits.is_free();
        // Depois de escolhida o botão fica, parado: sem ele, o foco se perderia.
        view! {
            <li class="card-row check-row" class:pending=move || state.read().0>
                <div class="card-text">
                    {texts}
                    {marks}
                    <span class="card-meta" role="status">
                        {move || state.read().1.clone()}
                    </span>
                </div>
                <button
                    type="button"
                    class="button outline"
                    aria-label=move || format!("{}: {name}", label())
                    aria-disabled=move || (!can()).to_string()
                    on:click=move |_| {
                        if untrack(can) {
                            self.ask(&id);
                        }
                    }
                >
                    {label}
                </button>
            </li>
        }
        .into_any()
    }

    /// Fica fora da janela da importação, e abre por cima dela.
    pub(super) fn window(self) -> AnyView {
        let title = Signal::derive(move || {
            let cards = self.target.read();
            let name = cards.first().map_or("", |card| card.shown_name());
            format!("Edição de {name}")
        });
        // Duas linhas do mesmo nome só se separam por isto.
        let marks = move || {
            let cards = self.target.read();
            cards.first().map(|card| card_marks(card, true).join(", "))
        };
        view! {
            <Dialog modal=self.modal title placement=Placement::Sheet>
                <p class="deck-hint">{marks}</p>
                {move || (self.draw)(self.work())}
            </Dialog>
        }
        .into_any()
    }
}

#[cfg(test)]
mod tests {
    use grimorio_core::{
        collection::{CollectionCardId, ImportedLine},
        csv::{CsvFound, csv_cards, parse_collection_csv},
        search::SearchError,
    };

    use super::loose;

    #[test]
    fn only_what_entered_without_edition_can_be_chosen() {
        let file = "Quantity,Name,Edition,Collector Number,Condition\n\
                    1,Opt,tst,99,NM\n2,Opt,,,NM\n1,Bolt,dup,,NM\n1,Shock,tst,3,NM\n1,Fora,,,NM\n\
                    4,Opt,,,NM\n1,Opt,,,DMG\n1,Bater,,,DMG\n";
        let rows = parse_collection_csv(file).expect("o arquivo").rows;
        let answers = [
            CsvFound::Lost,
            CsvFound::NoEdition,
            CsvFound::Versions(None),
            CsvFound::Unreached(SearchError::Offline),
            CsvFound::NoEdition,
            CsvFound::NoEdition,
            CsvFound::NoEdition,
            CsvFound::NoEdition,
        ];
        let found = csv_cards(&rows, &answers, None);
        let added = |id: &str| ImportedLine::Added(CollectionCardId(id.to_owned()));
        let entered = [
            added("a"),
            added("a"),
            added("b"),
            ImportedLine::Refused("não".into()),
            added("a"),
            added("c"),
            added("d"),
        ];
        let sent = rows.iter().enumerate().filter(|(at, _)| *at != 3);
        let all = loose(&found.cards, &entered, sent.map(|(_, row)| row), &found);
        let all: Vec<_> = all
            .iter()
            .map(|one| {
                (
                    &*one.id.0,
                    &*one.name,
                    one.copies,
                    format!("{} [{}]", one.lines.join(" | "), one.marks.join(" ")),
                )
            })
            .collect();
        assert_eq!(
            all,
            [
                ("a", "Opt", 7, "Opt: TST 99 | Opt [Comum NM]".to_owned()),
                (
                    "b",
                    "Bolt",
                    1,
                    "Bolt: DUP. Há mais de uma nesta coleção []".to_owned()
                ),
                ("c", "Opt", 1, "Opt [Comum DMG]".to_owned()),
                ("d", "Bater", 1, "Bater [DMG]".to_owned()),
            ]
        );
    }
}
