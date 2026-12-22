//! O aplicativo Android: a casca do Tauri que mostra as telas do `grimorio-ui`
//! num `WebView` e guarda o banco. As telas entram pelo binário `page`, em
//! WebAssembly.

#[cfg(not(target_arch = "wasm32"))]
pub mod bank;

#[cfg(target_os = "android")]
mod shell {
    use std::sync::OnceLock;

    use grimorio_calls::answer;
    use grimorio_core::storage::StoreError;
    use grimorio_store::Store;
    use tauri::ipc::{Invoke, InvokeBody};
    use tauri::{AppHandle, Manager, Wry};

    use crate::bank::{Bank, open_file};

    /// Arquivo novo, deste pacote. O do aplicativo antigo é outro, e fica como está.
    const FILE: &str = "grimorio.db";

    #[tauri::mobile_entry_point]
    #[expect(clippy::expect_used, reason = "sem o Tauri não há tela para o erro")]
    fn run() {
        let bank = OnceLock::new();
        tauri::Builder::default()
            .invoke_handler(move |invoke| handle(&bank, invoke))
            .run(tauri::generate_context!())
            .expect("o Tauri não abriu");
    }

    /// Os comandos da página. Comando `async` do Tauri viraria uma tarefa por pedido, e
    /// duas gravações seguidas poderiam trocar de ordem.
    fn handle(bank: &OnceLock<Bank>, invoke: Invoke<Wry>) -> bool {
        let Invoke {
            message, resolver, ..
        } = invoke;
        let bank = bank.get_or_init(|| {
            let app = message.webview_ref().app_handle().clone();
            Bank::start(move || open(&app), answer)
        });
        match message.command() {
            "store_open" => bank.open(move |status| resolver.resolve(status)),
            "store_call" => {
                let call = match message.payload() {
                    InvokeBody::Json(args) => args.get("call").and_then(|call| call.as_str()),
                    InvokeBody::Raw(_) => None,
                };
                let call = call.unwrap_or_default().to_owned();
                bank.call(call, move |answer| match answer {
                    Ok(answer) => resolver.resolve(answer),
                    Err(error) => resolver.reject(error),
                });
            }
            _ => return false,
        }
        true
    }

    fn open(app: &AppHandle) -> Result<Store, StoreError> {
        let folder = app.path().app_data_dir();
        let folder = folder.map_err(|error| StoreError::Failed(error.to_string()))?;
        open_file(&folder.join(FILE))
    }
}
