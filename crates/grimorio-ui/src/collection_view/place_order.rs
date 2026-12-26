//! A ordem dos locais: uma lista, com botões de subir e descer, e o arrastar pela alça. Vem no
//! pedaço de mudar a coleção. A ordem só vai ao banco no "Salvar".

use grimorio_core::collection::LocationId;
use leptos::prelude::*;

use super::place_work::{
    Ask, Names, Told, Wish, Work, arranged, buttons, names, start, trouble_line,
};
use crate::{
    Notices,
    add_card::focus_on,
    icons,
    parts::Icon,
    sortable::{SortableGrid, Sorter},
};

/// Os de agora, na ordem que a pessoa já tinha escolhido. Os que ela não viu vão para o fim.
fn merged(chosen: &Names, now: Names) -> Names {
    arranged(now, &ids(chosen), |(id, _)| id)
}

fn ids(rows: &Names) -> Vec<LocationId> {
    rows.iter().map(|(id, _)| id.clone()).collect()
}

/// O que a janela sabe.
#[derive(Clone, Copy)]
struct Order {
    /// Como estavam quando a pessoa começou.
    seen: StoredValue<Names>,
    rows: RwSignal<Names>,
    is_saving: RwSignal<bool>,
    /// O que o leitor de tela ouve.
    said: RwSignal<String>,
}

impl Order {
    fn place(self, id: &LocationId) -> Option<usize> {
        self.rows.read().iter().position(|(other, _)| other == id)
    }

    fn move_to(self, id: &LocationId, to: usize) {
        let Some(from) = untrack(|| self.place(id)).filter(|_| !self.is_saving.get_untracked())
        else {
            return;
        };
        let mut rows = self.rows.get_untracked();
        if from == to || to >= rows.len() {
            return;
        }
        let row = rows.remove(from);
        let (name, last) = (row.1.clone(), rows.len() + 1);
        rows.insert(to, row);
        self.rows.set(rows);
        self.said
            .set(format!("{name}: posição {} de {last}", to + 1));
    }

    /// Um passo, com o foco no mesmo botão do local que andou: mudar de lugar na página o tira.
    fn step(self, id: &LocationId, is_up: bool) {
        let Some(from) = untrack(|| self.place(id)) else {
            return;
        };
        let to = if is_up {
            from.checked_sub(1)
        } else {
            Some(from + 1)
        };
        let Some(to) = to else { return };
        self.move_to(id, to);
        let class = if is_up { "step-up" } else { "step-down" };
        let button = format!("dialog[open] [data-key=\"{}\"] .{class}", id.0);
        request_animation_frame(move || focus_on(&button));
    }
}

fn row(
    order: Order,
    sorter: Sorter,
    index: ReadSignal<usize>,
    row: (LocationId, String),
) -> AnyView {
    let (id, name) = row;
    let key = id.0.clone();
    let step = |is_up: bool| {
        let id = id.clone();
        let (verb, class, icon) = if is_up {
            ("Subir", "icon-button step-up", icons::CHEVRON_UP)
        } else {
            ("Descer", "icon-button step-down", icons::CHEVRON_DOWN)
        };
        let is_still = move || {
            let last = order.rows.read().len().saturating_sub(1);
            order.is_saving.get() || index.get() == if is_up { 0 } else { last }
        };
        view! {
            <button
                type="button"
                class=class
                aria-label=format!("{verb} {name}")
                aria-disabled=move || is_still().to_string()
                on:click=move |_| order.step(&id, is_up)
            >
                <Icon path=icon/>
            </button>
        }
        .into_any()
    };
    let (up, down) = (step(true), step(false));
    view! {
        <li
            class="order-row"
            class:dragged=move || sorter.is_dragged(index.get())
            style:transform=move || sorter.transform(index.get())
            data-key=key
        >
            // Os botões fazem o mesmo, para quem não arrasta.
            <span class="grip" aria-hidden="true">
                <Icon path=icons::GRIP/>
            </span>
            <span class="order-name">{name}</span>
            {up}
            {down}
        </li>
    }
    .into_any()
}

pub(super) fn order_form(work: Work) -> AnyView {
    let access = expect_context::<Notices>().access;
    let now = names(&work.locations());
    let order = Order {
        seen: StoredValue::new(now.clone()),
        rows: RwSignal::new(now),
        is_saving: RwSignal::new(false),
        said: RwSignal::new(String::new()),
    };
    let Order {
        seen,
        rows,
        is_saving,
        said,
    } = order;
    let trouble = RwSignal::new(String::new());
    let sorter = Sorter::by_grip(move |(id, to)| order.move_to(&LocationId(id), to));
    // O que muda com um deles na mão larga o arrasto.
    Effect::new(move || {
        let keys = ids(&rows.read()).into_iter().map(|id| id.0);
        sorter.follow(&keys.collect::<Vec<_>>());
    });
    let told = Callback::new(move |told| {
        is_saving.set(false);
        match told {
            Told::Changed => {
                let now = names(&work.locations());
                seen.set_value(now.clone());
                rows.update(|rows| *rows = merged(rows, now));
                let text = "Os locais mudaram enquanto você ordenava. Confira e salve de novo.";
                trouble.set(text.to_owned());
            }
            Told::Failed(text) => trouble.set(text),
            _ => work.done.run(None),
        }
        true
    });
    let save = move || {
        let (seen, wanted) = (seen.get_value(), ids(&rows.read_untracked()));
        if ids(&seen) == wanted {
            work.modal.close();
            return;
        }
        trouble.set(String::new());
        is_saving.set(true);
        access.revive();
        Ask {
            wish: Wish::Order(seen, wanted),
            work,
            told,
        }
        .send();
    };
    let rows = view! {
        <ForEnumerate
            each=move || rows.get()
            key=|row| row.clone()
            children=move |index, item| row(order, sorter, index, item)
        />
    };
    view! {
        {start("Use as setas, ou arraste pela alça.".into_any())}
        <SortableGrid sorter class="order-list">
            {rows}
        </SortableGrid>
        {trouble_line(trouble)}
        <p class="unseen" role="status">
            {said}
        </p>
        <div class="order-buttons">
            {buttons(work, "button primary", "Salvar", is_saving, save)}
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use grimorio_core::collection::LocationId;

    use super::{Names, merged};

    fn rows(keys: &str) -> Names {
        let row = |key: char| (LocationId(key.to_string()), key.to_string());
        keys.chars().map(row).collect()
    }

    #[test]
    fn the_new_list_keeps_the_chosen_order() {
        assert_eq!(merged(&rows("cab"), rows("abc")), rows("cab"));
        assert_eq!(merged(&rows("cab"), rows("abd")), rows("abd"));
        assert_eq!(merged(&rows("cba"), rows("dabc")), rows("cbad"));
    }
}
