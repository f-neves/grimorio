//! Os pedaços do programa. Na montagem de publicação cada um é outro arquivo, que o
//! `tools/split` separa do principal:
//!
//! - `deck`, com a tela do deck e a busca de cartas, pedido logo depois da lista de decks;
//! - `data`, com "Trazer meus dados", pedido só quando a pessoa abre a janela;
//! - `collection`, com as telas da coleção, pedido na primeira visita;
//! - `edit`, com o que muda a coleção, pedido no primeiro toque;
//! - `viewer`, com a carta ampliada, da coleção e do deck, pedido depois de a lista aparecer;
//! - `scan`, com a tela da câmera, só no aplicativo, pedido na primeira visita;
//! - o que mais de um usa, num terceiro arquivo, que o carregador pede junto com qualquer um
//!   deles e só uma vez.

use std::{pin::Pin, rc::Rc, time::Duration};

use grimorio_core::{
    backup::BackupStore,
    collection::{CollectionImport, CollectionStore, Place},
    csv::CsvSearch,
    search::CardSearch,
    storage::Reply,
    tags::Tag,
};
#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
use leptos::wasm_split::wasm_split;
use leptos::{
    prelude::*, task::spawn_local, wasm_bindgen::JsCast, wasm_split::SplitLoaderError, web_sys,
};
use wasm_bindgen_futures::JsFuture;

#[cfg(any(feature = "scan", debug_assertions))]
use crate::scan::screen::{SharedBatch, scan_view};
use crate::{
    backup::{BackupView, import_backup},
    card_viewer::{Viewer, open_cards},
    collection_view::{
        add_work::{AddWork, add_work},
        card_work::{CardWork, card_work},
        collection_view,
        csv_window::{ImportWork, import_work},
        csv_work::{CsvWork, csv_work},
        file_work::{FileWork, file_work},
        move_work::{MoveWork, move_work},
        place_work::{Work, place_work},
    },
    deck_screen::deck_view,
    import_list::{ImportSlots, import_list},
    open_deck::OpenDeck,
    scan::ScanStores,
};

/// Traz a busca de cartas, uma só por página. `None` quando o pedaço não chega: vale
/// pedir de novo.
pub type LoadCards = Rc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<Rc<dyn CardSearch>>>>>>;

/// Traz os pedidos do backup ao banco, que vêm no pedaço de "Trazer meus dados". `None` como
/// na busca.
pub type LoadBackups = Rc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<Rc<dyn BackupStore>>>>>>;

/// Traz os pedidos da coleção ao banco, que vêm no pedaço dela. `None` como na busca.
pub type LoadCollection = Rc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<CollectionStores>>>>>;

/// Traz o que importar um arquivo pede, no pedaço de "Trazer meus dados". `None` também se a busca
/// de cartas, que é uma só, ainda não veio.
pub type LoadImports = Rc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<ImportStores>>>>>;

/// Traz o que a tela da câmera pede, no pedaço dela. `None` como na busca. Chamada uma vez só, se der
/// certo: há um leitor por página.
pub type LoadScan = Rc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<ScanStores>>>>>;

/// O que importar um arquivo de coleção pede.
#[derive(Clone)]
#[expect(
    missing_debug_implementations,
    reason = "as interfaces não se escrevem"
)]
pub struct ImportStores {
    /// Grava.
    pub cards: Rc<dyn CollectionImport>,
    /// Acha as edições, pela mesma busca das outras telas.
    pub search: Rc<dyn CsvSearch>,
}

/// O que a tela da coleção pede ao banco.
#[derive(Clone)]
#[expect(
    missing_debug_implementations,
    reason = "as interfaces não se escrevem"
)]
pub struct CollectionStores {
    pub cards: Rc<dyn CollectionStore>,
    /// As etiquetas, para o nome delas.
    pub tags: Rc<dyn Fn() -> Reply<Vec<Tag>>>,
}

/// Prazo do `index.html`, que é pequeno. O do pedaço está em `tools/split`.
const PAGE_WAIT: Duration = Duration::from_secs(10);

/// Desenha um deck aberto.
pub(crate) type DeckView = fn(&OpenDeck, Rc<dyn CardSearch>) -> AnyView;

/// Separada: chamar esta função baixa o pedaço antes. Só o que passa por ela, ou por
/// outra com o mesmo nome de pedaço, sai do arquivo principal.
#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
#[wasm_split(deck, wasm_split_path = leptos::wasm_split, fallible)]
fn view_code() -> Result<DeckView, SplitLoaderError> {
    Ok(deck_view)
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn view_code() -> Result<DeckView, SplitLoaderError> {
    Ok(deck_view)
}

/// Liga a importação da lista colada à tela do deck.
pub(crate) type ListView = fn(&ImportSlots) -> AnyView;

#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
#[wasm_split(data, wasm_split_path = leptos::wasm_split, fallible)]
fn list_code() -> Result<ListView, SplitLoaderError> {
    Ok(import_list)
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn list_code() -> Result<ListView, SplitLoaderError> {
    Ok(import_list)
}

#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
#[wasm_split(data, wasm_split_path = leptos::wasm_split, fallible)]
fn backup_code() -> Result<BackupView, SplitLoaderError> {
    Ok(import_backup)
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn backup_code() -> Result<BackupView, SplitLoaderError> {
    Ok(import_backup)
}

/// Liga a importação de um arquivo à tela da coleção.
pub(crate) type CsvView = fn(CsvWork) -> AnyView;

#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
#[wasm_split(data, wasm_split_path = leptos::wasm_split, fallible)]
fn csv_code() -> Result<CsvView, SplitLoaderError> {
    Ok(csv_work)
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn csv_code() -> Result<CsvView, SplitLoaderError> {
    Ok(csv_work)
}

/// Desenha a tela da câmera.
#[cfg(any(feature = "scan", debug_assertions))]
pub(crate) type ScanView = fn(ScanStores, SharedBatch) -> AnyView;

#[cfg(all(target_arch = "wasm32", not(debug_assertions), feature = "scan"))]
#[wasm_split(scan, wasm_split_path = leptos::wasm_split, fallible)]
fn scan_code() -> Result<ScanView, SplitLoaderError> {
    Ok(scan_view)
}

#[cfg(any(debug_assertions, all(feature = "scan", not(target_arch = "wasm32"))))]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn scan_code() -> Result<ScanView, SplitLoaderError> {
    Ok(scan_view)
}

/// O pedaço da câmera, com a leva, que dura mais que a tela.
#[cfg(any(feature = "scan", debug_assertions))]
#[derive(Clone, Copy)]
pub(crate) struct ScanCode {
    stores: StoredValue<LoadScan, LocalStorage>,
    part: Part<(ScanView, ScanStores)>,
    pub(crate) batch: SharedBatch,
}

#[cfg(any(feature = "scan", debug_assertions))]
impl ScanCode {
    pub(crate) fn new(stores: LoadScan) -> Self {
        Self {
            stores: StoredValue::new_local(stores),
            part: Part::new(),
            batch: RwSignal::default(),
        }
    }

    pub(crate) fn get(self) -> Code<(ScanView, ScanStores)> {
        self.part.get()
    }

    pub(crate) fn load(self) {
        let stores = self.stores.get_value();
        self.part
            .load(async move { Some((scan_code().await.ok()?, stores().await?)) });
    }
}

/// O que faz a coleção ser lida de novo.
#[derive(Clone, Copy)]
pub(crate) struct Changes {
    /// Quantas vezes o que está na tela pode ter deixado de valer. Lê já.
    pub(crate) again: RwSignal<u32>,
    /// Quantas dessas vezes outro pode ter mudado as linhas: o banco saiu e voltou, ou entrou um
    /// backup. Até reler, nada se muda.
    pub(crate) lost: RwSignal<u32>,
    /// O `lost` de quando se leram os locais que estão na tela.
    pub(crate) shelved: RwSignal<u32>,
    /// Quantos lotes de fichas já chegaram da internet. Lê com calma: vem um por segundo.
    pub(crate) arrived: RwSignal<u32>,
    /// Quantas buscas de fichas estão em curso.
    pub(crate) fetching: RwSignal<u32>,
}

impl Changes {
    /// Os locais da tela podem ser de antes de o banco sair e voltar?
    pub(crate) fn has_old_shelves(self) -> bool {
        self.shelved.get() != self.lost.get()
    }
}

/// Desenha a coleção: os locais, ou as cartas de um lugar.
pub(crate) type CollectionView = fn(Option<Place>, CollectionStores, Changes) -> AnyView;

#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
#[wasm_split(collection, wasm_split_path = leptos::wasm_split, fallible)]
fn collection_code() -> Result<CollectionView, SplitLoaderError> {
    Ok(collection_view)
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn collection_code() -> Result<CollectionView, SplitLoaderError> {
    Ok(collection_view)
}

/// Desenha o que há na janela da carta ampliada.
pub(crate) type ViewerView = fn(Viewer, Memo<String>, Option<Callback<(), AnyView>>) -> AnyView;

#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
#[wasm_split(viewer, wasm_split_path = leptos::wasm_split, fallible)]
fn viewer_code() -> Result<ViewerView, SplitLoaderError> {
    Ok(open_cards)
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn viewer_code() -> Result<ViewerView, SplitLoaderError> {
    Ok(open_cards)
}

/// Desenha o que muda a coleção.
#[derive(Clone, Copy)]
pub(crate) struct EditView {
    /// Os locais.
    pub(crate) places: fn(Work) -> AnyView,
    /// O que as cartas são.
    pub(crate) cards: fn(CardWork) -> AnyView,
    /// Para onde elas vão.
    pub(crate) moving: fn(MoveWork) -> AnyView,
    /// Uma carta nova.
    pub(crate) add: fn(AddWork) -> AnyView,
    /// A coleção num arquivo.
    pub(crate) files: fn(FileWork) -> AnyView,
    /// Um arquivo na coleção.
    pub(crate) import: fn(&ImportWork) -> AnyView,
}

fn edit_view() -> EditView {
    EditView {
        places: place_work,
        cards: card_work,
        moving: move_work,
        add: add_work,
        files: file_work,
        import: import_work,
    }
}

#[cfg(all(target_arch = "wasm32", not(debug_assertions)))]
#[wasm_split(edit, wasm_split_path = leptos::wasm_split, fallible)]
fn edit_code() -> Result<EditView, SplitLoaderError> {
    Ok(edit_view())
}

#[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
#[expect(clippy::unused_async, reason = "a separada espera o arquivo")]
async fn edit_code() -> Result<EditView, SplitLoaderError> {
    Ok(edit_view())
}

/// Por que o pedaço não veio.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CodeError {
    Unreached,
    /// O site já é de outra montagem, e o pedaço desta saiu de lá.
    Outdated,
}

#[derive(Clone)]
pub(crate) enum Code<T> {
    Loading,
    Ready(T),
    Missing(CodeError),
}

/// Como está o pedido de um pedaço. Não depende do que vem nele, e o código é um só.
#[derive(Clone, Copy)]
struct Asking {
    status: RwSignal<Code<()>>,
    is_asked: StoredValue<bool>,
}

impl Asking {
    fn new() -> Self {
        Self {
            status: RwSignal::new(Code::Loading),
            is_asked: StoredValue::new(false),
        }
    }

    /// `ask` guarda o que veio, e diz se veio.
    fn load(self, ask: Pin<Box<dyn Future<Output = bool>>>) {
        if self.is_asked.get_value() {
            return;
        }
        self.is_asked.set_value(true);
        if !matches!(*self.status.read_untracked(), Code::Loading) {
            self.status.set(Code::Loading);
        }
        spawn_local(async move {
            let status = if ask.await {
                Code::Ready(())
            } else if is_outdated().await {
                Code::Missing(CodeError::Outdated)
            } else {
                Code::Missing(CodeError::Unreached)
            };
            // Quem pediu pode já ter saído da tela.
            let is_here = matches!(status, Code::Ready(()));
            let _ = self.is_asked.try_set_value(is_here);
            let _ = self.status.try_set(status);
        });
    }
}

/// Um pedaço que se pede, e o que veio nele.
struct Part<T: 'static> {
    asking: Asking,
    found: StoredValue<Option<T>, LocalStorage>,
}

impl<T> Clone for Part<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for Part<T> {}

impl<T: Clone> Part<T> {
    fn new() -> Self {
        Self {
            asking: Asking::new(),
            found: StoredValue::new_local(None),
        }
    }

    fn get(self) -> Code<T> {
        match self.asking.status.get() {
            Code::Loading => Code::Loading,
            Code::Missing(error) => Code::Missing(error),
            Code::Ready(()) => self.found.get_value().map_or(Code::Loading, Code::Ready),
        }
    }

    /// Por que não veio. `None` também enquanto está a caminho.
    fn error(self) -> Option<CodeError> {
        match *self.asking.status.read() {
            Code::Missing(error) => Some(error),
            _ => None,
        }
    }

    /// Pede o pedaço, se ele não veio nem está a caminho. O que falhou é pedido de novo.
    fn load(self, ask: impl Future<Output = Option<T>> + 'static) {
        self.asking.load(Box::pin(async move {
            let found = ask.await;
            let has_come = found.is_some();
            let _ = self.found.try_set_value(found);
            has_come
        }));
    }
}

/// O pedaço do deck: um por página.
#[derive(Clone, Copy)]
pub(crate) struct DeckCode {
    cards: StoredValue<LoadCards, LocalStorage>,
    part: Part<(DeckView, Rc<dyn CardSearch>)>,
}

impl DeckCode {
    pub(crate) fn new(cards: LoadCards) -> Self {
        Self {
            cards: StoredValue::new_local(cards),
            part: Part::new(),
        }
    }

    pub(crate) fn get(self) -> Code<(DeckView, Rc<dyn CardSearch>)> {
        self.part.get()
    }

    pub(crate) fn error(self) -> Option<CodeError> {
        self.part.error()
    }

    /// Com ele vêm também as atualizações do índice de nomes.
    pub(crate) fn load(self) {
        let cards = self.cards.get_value();
        self.part.load(async move {
            // Um depois do outro: a busca que começa e não é usada continuaria baixando o
            // índice, junto com a da nova tentativa.
            let view = view_code().await.ok()?;
            Some((view, cards().await?))
        });
    }
}

/// O pedaço de "Trazer meus dados". Cada tela tem o seu, e o carregador só baixa uma vez.
#[derive(Clone, Copy)]
pub(crate) struct ListCode(Part<ListView>);

impl ListCode {
    pub(crate) fn new() -> Self {
        Self(Part::new())
    }

    pub(crate) fn get(self) -> Code<ListView> {
        self.0.get()
    }

    pub(crate) fn error(self) -> Option<CodeError> {
        self.0.error()
    }

    pub(crate) fn load(self) {
        self.0.load(async { list_code().await.ok() });
    }
}

/// O pedaço de mudar a coleção.
#[derive(Clone, Copy)]
pub(crate) struct EditCode(Part<EditView>);

impl EditCode {
    pub(crate) fn new() -> Self {
        Self(Part::new())
    }

    pub(crate) fn get(self) -> Code<EditView> {
        self.0.get()
    }

    pub(crate) fn error(self) -> Option<CodeError> {
        self.0.error()
    }

    pub(crate) fn load(self) {
        self.0.load(async { edit_code().await.ok() });
    }
}

/// O pedaço da carta ampliada: um por página. Se cada tela tivesse o seu, abrir a carta logo
/// depois de entrar em outra lista passaria outra vez pela espera.
#[derive(Clone, Copy)]
pub(crate) struct ViewerCode(Part<ViewerView>);

impl ViewerCode {
    pub(crate) fn new() -> Self {
        Self(Part::new())
    }

    pub(crate) fn get(self) -> Code<ViewerView> {
        self.0.get()
    }

    pub(crate) fn error(self) -> Option<CodeError> {
        self.0.error()
    }

    pub(crate) fn load(self) {
        self.0.load(async { viewer_code().await.ok() });
    }
}

/// Quem traz os pedidos do backup, para as telas do aplicativo inteiro.
#[derive(Clone, Copy)]
struct Backups(StoredValue<LoadBackups, LocalStorage>);

/// O mesmo, para importar um arquivo.
#[derive(Clone, Copy)]
struct Imports(StoredValue<LoadImports, LocalStorage>);

pub(crate) fn provide_loaders(backups: LoadBackups, imports: LoadImports) {
    provide_context(Backups(StoredValue::new_local(backups)));
    provide_context(Imports(StoredValue::new_local(imports)));
}

/// A importação de um arquivo de coleção, no pedaço de "Trazer meus dados".
#[derive(Clone, Copy)]
pub(crate) struct CsvCode {
    imports: Imports,
    part: Part<(CsvView, ImportStores)>,
}

impl CsvCode {
    pub(crate) fn new() -> Self {
        Self {
            imports: expect_context(),
            part: Part::new(),
        }
    }

    pub(crate) fn get(self) -> Code<(CsvView, ImportStores)> {
        self.part.get()
    }

    pub(crate) fn error(self) -> Option<CodeError> {
        self.part.error()
    }

    /// Só depois de o pedaço do deck chegar: é nele que a busca de cartas nasce.
    pub(crate) fn load(self) {
        let imports = self.imports.0.get_value();
        self.part.load(async move {
            let view = csv_code().await.ok()?;
            Some((view, imports().await?))
        });
    }
}

/// A importação do backup, no mesmo pedaço, com o banco dela.
#[derive(Clone, Copy)]
pub(crate) struct BackupCode {
    backups: Backups,
    part: Part<(BackupView, Rc<dyn BackupStore>)>,
}

impl BackupCode {
    /// `None` sem banco.
    pub(crate) fn new() -> Option<Self> {
        Some(Self {
            backups: use_context()?,
            part: Part::new(),
        })
    }

    pub(crate) fn get(self) -> Code<(BackupView, Rc<dyn BackupStore>)> {
        self.part.get()
    }

    pub(crate) fn load(self) {
        let backups = self.backups.0.get_value();
        self.part.load(async move {
            let view = backup_code().await.ok()?;
            Some((view, backups().await?))
        });
    }
}

/// O pedaço da coleção: um por página.
#[derive(Clone, Copy)]
pub(crate) struct CollectionCode {
    store: StoredValue<LoadCollection, LocalStorage>,
    part: Part<(CollectionView, CollectionStores)>,
    pub(crate) changes: Changes,
}

impl CollectionCode {
    pub(crate) fn new(store: LoadCollection) -> Self {
        Self {
            store: StoredValue::new_local(store),
            part: Part::new(),
            changes: Changes {
                again: RwSignal::new(0),
                lost: RwSignal::new(0),
                arrived: RwSignal::new(0),
                shelved: RwSignal::new(0),
                fetching: RwSignal::new(0),
            },
        }
    }

    pub(crate) fn get(self) -> Code<(CollectionView, CollectionStores)> {
        self.part.get()
    }

    pub(crate) fn load(self) {
        let store = self.store.get_value();
        self.part.load(async move {
            let view = collection_code().await.ok()?;
            Some((view, store().await?))
        });
    }

    /// O que está na tela pode não ser o que o banco tem.
    pub(crate) fn reread(self) {
        self.changes.lost.update(|lost| *lost += 1);
        self.reread_data();
    }

    /// Chegaram fichas. As linhas, com os números delas, são as mesmas.
    pub(crate) fn reread_data(self) {
        self.changes.again.update(|again| *again += 1);
    }
}

/// O site publicado já aponta para outra montagem? Os nomes dos arquivos levam o resumo
/// dela, então basta procurar no `index.html` de agora o nome do programa desta página.
async fn is_outdated() -> bool {
    let program = document().query_selector("link[rel=modulepreload]");
    let program = program.ok().flatten();
    let program = program.and_then(|link| link.get_attribute("href"));
    let page = current_page().await;
    program.is_some_and(|program| page.is_some_and(|page| is_other_build(&page, &program)))
}

async fn current_page() -> Option<String> {
    let abort = web_sys::AbortController::new().ok()?;
    let init = web_sys::RequestInit::new();
    init.set_signal(Some(&abort.signal()));
    let timer = set_timeout_with_handle(move || abort.abort(), PAGE_WAIT).ok()?;
    let page = fetch_page(&init).await;
    timer.clear();
    page
}

async fn fetch_page(init: &web_sys::RequestInit) -> Option<String> {
    // O endereço nunca pedido passa por fora do que o navegador guardou.
    let address = format!("/?{}", js_sys::Date::now());
    let reply = JsFuture::from(window().fetch_with_str_and_init(&address, init)).await;
    let reply: web_sys::Response = reply.ok()?.dyn_into().ok()?;
    let text = JsFuture::from(reply.text().ok()?).await.ok()?;
    text.as_string().filter(|_| reply.ok())
}

/// Sem o programa nenhum, a página não é a do Grimório: uma rede com tela de entrada
/// responde qualquer endereço com a dela.
fn is_other_build(page: &str, program: &str) -> bool {
    page.contains("modulepreload") && !page.contains(program)
}

#[cfg(test)]
mod tests {
    use super::is_other_build;

    #[test]
    fn only_another_build_asks_for_a_reload() {
        let page = r#"<link rel="modulepreload" href="/grimorio-web-1.js">"#;
        assert!(!is_other_build(page, "/grimorio-web-1.js"));
        assert!(is_other_build(page, "/grimorio-web-2.js"));
        assert!(!is_other_build(
            "<title>Entre na rede</title>",
            "/grimorio-web-1.js"
        ));
    }
}
