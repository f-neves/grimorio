//! O banco visto pela tela: se está aberto, quem está com ele e o que a pessoa pode
//! fazer. As gravações não passam por aqui.

#![expect(unreachable_pub, reason = "a macro component troca pub(crate) por pub")]

use std::{cell::RefCell, fmt, pin::Pin, rc::Rc};

use grimorio_core::{
    decks::DeckStore,
    storage::{StoreAccess, StoreError, StoreStatus, TakeOver},
};
use leptos::{html, prelude::*, wasm_bindgen::JsCast, web_sys};

use crate::{
    deck_code::{LoadBackups, LoadCards, LoadCollection, LoadImports},
    failure::can_retry,
    modal::Modal,
    waiting::PATIENCE,
};

/// Entrega um arquivo à pessoa: o nome com a extensão, o tipo (`text/csv` ou `text/plain`) e o
/// texto. `true` é que ele foi salvo e `false`, que não foi, sem nada a explicar. O erro é a frase
/// para a tela. É um pedido por vez.
pub type SaveFile =
    Rc<dyn Fn(String, &'static str, String) -> Pin<Box<dyn Future<Output = Result<bool, String>>>>>;

/// O banco deste aparelho, com as duas metades da mesma ligação.
#[derive(Clone)]
pub struct Stores {
    /// Os decks.
    pub decks: Rc<dyn DeckStore>,
    /// Se o banco está ao alcance.
    pub access: Rc<dyn StoreAccess>,
    /// Traz a busca de cartas. A página a chama uma vez só: é a busca que conta os
    /// pedidos à rede.
    pub cards: LoadCards,
    /// Traz os pedidos do backup, com o pedaço da importação.
    pub backups: LoadBackups,
    /// Traz os pedidos da coleção.
    pub collection: LoadCollection,
    /// Traz o que importar um arquivo pede, com o pedaço da importação. Só depois de `cards`.
    pub imports: LoadImports,
    /// Entrega um arquivo.
    pub save: SaveFile,
    /// O que muda entre o site e o aplicativo nos avisos.
    pub advice: Advice,
    /// O leitor de cartas pela câmera, se este aparelho tem um. O site publicado não tem nem o
    /// código da tela.
    #[cfg(any(feature = "scan", debug_assertions))]
    pub scan: Option<crate::scan::ScanStores>,
}

impl fmt::Debug for Stores {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Stores")
            .field("status", &self.access.status())
            .field("advice", &self.advice)
            .finish_non_exhaustive()
    }
}

/// Frases inteiras, para o fim de um aviso.
#[derive(Clone, Copy, Debug)]
pub struct Advice {
    /// Como chegar à versão nova do programa.
    pub update: &'static str,
    /// O que fazer se tentar de novo não resolver.
    pub restart: &'static str,
    /// O que fazer se uma parte do programa não chegar.
    pub unreached: &'static str,
    /// O que houve com o arquivo que a pessoa exportou.
    pub saved: &'static str,
}

#[derive(Clone, Copy)]
pub(crate) struct Access {
    store: StoredValue<Rc<dyn StoreAccess>, LocalStorage>,
    pub(crate) advice: Advice,
    status: RwSignal<StoreStatus>,
    /// Está abrindo há mais que [`PATIENCE`].
    is_slow: RwSignal<bool>,
    /// Quantas aberturas já houve. O relógio de uma anterior não vale.
    openings: StoredValue<u32>,
    /// Quem tinha o foco quando outra aba levou o banco.
    focused: StoredValue<Option<web_sys::HtmlElement>, LocalStorage>,
}

impl Access {
    pub(crate) fn new(store: Rc<dyn StoreAccess>, advice: Advice) -> Self {
        let access = Self {
            status: RwSignal::new(store.status()),
            store: StoredValue::new_local(store),
            advice,
            is_slow: RwSignal::new(false),
            openings: StoredValue::new(0),
            focused: StoredValue::new_local(None),
        };
        access.time_the_opening();
        access
    }

    /// Acompanha o banco. `reread` roda quando o que a tela mostra pode não valer mais.
    ///
    /// No aplicativo, pedir algo ao banco que falhou manda abrir de novo. A abertura que falha
    /// como a anterior não traz nada para reler, e reler seria abrir sem fim o que não abre.
    pub(crate) fn watch(self, reread: impl Fn() + 'static) {
        // Como terminou a última abertura.
        let last = RefCell::new(self.store.with_value(|store| store.status()));
        let changed = move |status: StoreStatus| {
            if is_in_other_tab(&status) && !untrack(|| self.is_in_other_tab()) {
                let active = document().active_element();
                self.focused
                    .set_value(active.and_then(|active| active.dyn_into().ok()));
            }
            let is_news = match status {
                StoreStatus::Ready => true,
                StoreStatus::Failed(_) => *last.borrow() != status,
                _ => false,
            };
            if is_news {
                *last.borrow_mut() = status.clone();
            }
            self.status.set(status);
            self.time_the_opening();
            if is_news {
                reread();
            }
        };
        self.store
            .with_value(|store| store.watch(Box::new(changed)));
    }

    /// Está abrindo, ou abre sozinho quando a outra aba deixar.
    pub(crate) fn is_coming(self) -> bool {
        self.status
            .with(|status| *status == StoreStatus::Opening || is_in_other_tab(status))
    }

    /// Outra aba está com o banco: repetir uma chamada só falharia de novo.
    pub(crate) fn is_in_other_tab(self) -> bool {
        self.status.with(is_in_other_tab)
    }

    /// Por que o banco não abriu, se é o caso.
    pub(crate) fn failed(self) -> Option<StoreError> {
        match &*self.status.read() {
            StoreStatus::Failed(error) => Some(error.clone()),
            _ => None,
        }
    }

    /// Está demorando para abrir?
    pub(crate) fn is_slow(self) -> bool {
        self.is_slow.get()
    }

    /// Abre de novo, com a abertura presa ou falha.
    pub(crate) fn retry(self) {
        self.store.with_value(|store| store.retry());
        // Se já estava abrindo, o estado não muda e ninguém avisa.
        self.time_the_opening();
    }

    /// Abre de novo, se o banco falhou de um jeito que pode ter passado. Vem antes de
    /// repetir uma chamada: sem isso ela só voltaria com o mesmo erro.
    pub(crate) fn revive(self) {
        let can_revive = self.status.with_untracked(
            |status| matches!(status, StoreStatus::Failed(error) if can_retry(error)),
        );
        if can_revive {
            self.retry();
        }
    }

    fn time_the_opening(self) {
        self.is_slow.set(false);
        self.openings.update_value(|openings| *openings += 1);
        let opening = self.openings.get_value();
        let is_opening = move || {
            self.openings.get_value() == opening
                && self
                    .status
                    .with_untracked(|status| *status == StoreStatus::Opening)
        };
        if is_opening() {
            let check = move || {
                if is_opening() {
                    self.is_slow.set(true);
                }
            };
            set_timeout(check, PATIENCE);
        }
    }

    /// O erro do banco, para quem usa o programa.
    pub(crate) fn explain(self, error: &StoreError) -> String {
        let Advice {
            update, restart, ..
        } = self.advice;
        match error {
            StoreError::InUse => {
                "Os dados estão em uso em outra aba.".to_owned()
            }
            StoreError::NewerSchema { .. } => {
                format!("Os dados deste aparelho são de uma versão mais nova do Grimório. {update}")
            }
            StoreError::OutdatedPage => {
                format!("Saiu uma versão nova do Grimório. {update}")
            }
            StoreError::NoSpace => "Falta espaço neste aparelho. Libere espaço e tente de novo.".to_owned(),
            StoreError::NotFound => "Ele não existe mais.".to_owned(),
            StoreError::CannotUndo => "Não dá mais para desfazer.".to_owned(),
            StoreError::NameTaken => "Já existe outro com este nome.".to_owned(),
            StoreError::TooManyTags => {
                "Já são 5 mil etiquetas, contando as importadas, e é o máximo. Apague alguma antes de criar outra."
                    .to_owned()
            }
            StoreError::Invalid(reason) => format!("O pedido não foi aceito: {reason}."),
            StoreError::Unsupported => {
                "Este navegador não deixa o Grimório guardar dados no aparelho. Atualize o navegador ou abra em outro, fora da janela anônima."
                    .to_owned()
            }
            // `Failed`, `Interrupted` e o que vier depois.
            _ => format!("O banco deste aparelho não respondeu como devia. {restart}"),
        }
    }
}

fn is_in_other_tab(status: &StoreStatus) -> bool {
    matches!(status, StoreStatus::InOtherTab(_))
}

/// Outra aba está com o banco: diz isso e oferece trazê-lo. Fora desse estado, nada.
#[component]
pub(crate) fn OtherTab(access: Access) -> impl IntoView {
    let turn = Memo::new(move |_| match &*access.status.read() {
        StoreStatus::InOtherTab(turn) => Some(*turn),
        _ => None,
    });
    let is_here = Memo::new(move |_| turn.get().is_some());
    let text = move || match turn.get()? {
        TakeOver::NotAsked => Some(
            "O Grimório está aberto em outra aba, e só uma por vez usa os dados. Se você acabou de fechá-la, espere alguns segundos.",
        ),
        TakeOver::Asked => Some("Pedindo à outra aba. Se ela estiver gravando, termina antes."),
        TakeOver::NoAnswer => {
            Some("A outra aba não respondeu. Feche a outra aba: esta continua sozinha em seguida.")
        }
    };
    let is_asking = move || turn.get() == Some(TakeOver::Asked);
    let label = move || {
        if turn.get() == Some(TakeOver::NoAnswer) {
            "Pedir de novo"
        } else {
            "Usar nesta aba"
        }
    };
    move || {
        is_here.get().then(|| {
            view! {
                <p role="status">{text}</p>
                <button
                    type="button"
                    class="button primary"
                    aria-disabled=move || is_asking().to_string()
                    on:click=move |_| access.store.with_value(|store| store.take_over())
                >
                    {label}
                </button>
            }
        })
    }
}

/// Cobre a tela enquanto outra aba está com o banco. A tela continua montada por baixo:
/// quando o banco volta, a pessoa está onde parou.
#[component]
pub(crate) fn OtherTabCover(access: Access) -> impl IntoView {
    let is_covered = Memo::new(move |_| access.is_in_other_tab());
    let panel = NodeRef::<html::Section>::new();
    Effect::new(move |was_covered: Option<bool>| {
        let is_covered = is_covered.get();
        if is_covered && !Modal::any_open() {
            if let Some(panel) = panel.get() {
                let _ = panel.focus();
            }
        } else if was_covered == Some(true)
            && !is_covered
            && let Some(focused) = access.focused.try_update_value(Option::take).flatten()
            && !Modal::any_open()
        {
            let _ = focused.focus();
        }
        is_covered
    });
    move || {
        is_covered.get().then(|| {
            view! {
                <div class="cover">
                    <section
                        node_ref=panel
                        class="cover-panel"
                        tabindex="-1"
                        aria-label="Aberto em outra aba"
                        data-other-tab=""
                    >
                        <h2 class="dialog-title">"Aberto em outra aba"</h2>
                        <OtherTab access/>
                    </section>
                </div>
            }
        })
    }
}

/// Outra aba está com o banco, e a tela por baixo não aceita nada.
pub(crate) fn is_covered(access: Option<Access>) -> bool {
    access.is_some_and(Access::is_in_other_tab)
}
