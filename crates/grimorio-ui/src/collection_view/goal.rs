//! A lista dos locais de uma janela da coleção.

use grimorio_core::collection::{Place, Shelves};
use leptos::prelude::*;

use super::{Found, ready};
use crate::add_card::picker;

/// O local escolhido, que fica de uma carta para a outra.
#[derive(Clone, Copy)]
pub(super) struct Goal {
    label: &'static str,
    pub(super) place: RwSignal<Place>,
    /// Os que há, com "Sem local".
    all: Memo<Vec<(Place, String)>>,
}

impl Goal {
    /// `first` vem antes de "Sem local".
    pub(super) fn new(
        label: &'static str,
        shelves: RwSignal<Found<Shelves>>,
        place: Place,
        first: Vec<(Place, String)>,
    ) -> Self {
        let all = Memo::new(move |_| {
            let mut all = first.clone();
            all.push((Place::Unplaced, "Sem local".to_owned()));
            if let Some(shelves) = ready(&shelves.read()) {
                let locations = shelves.locations.iter();
                all.extend(
                    locations.map(|one| (Place::Location(one.id.clone()), one.name.clone())),
                );
            }
            all
        });
        Self {
            label,
            place: RwSignal::new(place),
            all,
        }
    }

    /// Onde ele está na lista. `None` se saiu da coleção com a janela aberta.
    pub(super) fn at(self) -> Option<usize> {
        let place = self.place.read();
        self.all.read().iter().position(|(id, _)| *id == *place)
    }

    /// Ele e o nome.
    pub(super) fn chosen(self) -> Option<(Place, String)> {
        let at = self.at()?;
        self.all.read().get(at).cloned()
    }

    pub(super) fn picker(self) -> AnyView {
        // O que saiu não passa a outro calado: a pessoa escolhe de novo.
        let is_gone = Memo::new(move |_| self.at().is_none());
        let labels = Memo::new(move |_| {
            let ask = is_gone.get().then(|| "Escolha o local".to_owned());
            let all = self.all.read();
            let names = all.iter().map(|(_, name)| name.clone());
            ask.into_iter().chain(names).collect::<Vec<_>>()
        });
        let pick = move |at: usize| {
            let at = at.checked_sub(usize::from(is_gone.get_untracked()));
            let all = self.all.read_untracked();
            if let Some((place, _)) = at.and_then(|at| all.get(at)) {
                self.place.set(place.clone());
            }
        };
        let trouble = move || {
            let text = "O local escolhido não existe mais. Escolha outro.";
            is_gone.get().then_some(text)
        };
        view! {
            {picker(
                self.label,
                labels.into(),
                Signal::derive(move || self.at().unwrap_or_default()),
                Callback::new(pick),
            )}
            <p class="deck-hint" role="status">
                {trouble}
            </p>
        }
        .into_any()
    }
}
