//! O índice de impressões do aplicativo, que se baixa do site.

use grimorio_calls::Remote;
use grimorio_core::storage::{StoreAccess, StoreStatus};
use grimorio_scryfall::{FetchIndex, PrintKeeper};
use wasm_bindgen_futures::spawn_local;

use crate::link::Link;

/// O endereço que o `tauri.conf.json` libera.
const SITE: &str = concat!(env!("GRIMORIO_SITE"), "/");

/// Cada vez que o banco abre, confere se já é hora de procurar um índice mais novo. O primeiro só
/// se baixa quando a pessoa pede, na tela da câmera.
pub(crate) fn keep_prints(store: &Remote<Link>, access: &Link) -> PrintKeeper {
    let site = FetchIndex::new(SITE);
    let keeper = PrintKeeper::new(site, store.clone(), spawn_local);
    let ours = keeper.clone();
    let check = move |status| {
        if status == StoreStatus::Ready {
            ours.check();
        }
    };
    check(access.status());
    access.watch(Box::new(check));
    keeper
}
