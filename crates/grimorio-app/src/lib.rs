//! O aplicativo Android: a casca do Tauri que mostra as telas do `grimorio-ui`
//! num `WebView` e guarda o banco. As telas entram pelo binário `page`, em
//! WebAssembly.

#[cfg(not(target_arch = "wasm32"))]
pub mod bank;
pub mod opening;

#[cfg(target_os = "android")]
mod shell {
    use std::collections::HashMap;
    use std::error::Error;
    use std::sync::Arc;
    use std::time::Duration;

    use grimorio_calls::answer;
    use grimorio_core::storage::StoreError;
    use grimorio_store::{BackupFolder, CardFolder, Store};
    use tauri::ipc::{Channel, Invoke, InvokeBody};
    use tauri::plugin::{self, PluginApi, TauriPlugin};
    use tauri::{AppHandle, Manager, Wry};

    use crate::bank::{Bank, open_file};

    /// Arquivo novo, deste pacote. O do aplicativo antigo é outro, e fica como está.
    const FILE: &str = "grimorio.db";
    /// A pasta do índice de nomes, que se baixa de novo se sumir.
    const CARDS: &str = "cartas";
    /// Onde o backup do aplicativo antigo fica enquanto é importado.
    const BACKUPS: &str = "backup-que-chega";

    /// De onde o Tauri serve a página, em toda montagem que fazemos. Com `useHttpsScheme` ou com
    /// servidor de desenvolvimento (`devUrl`), a origem é outra, e a trava recusaria a própria
    /// página: mude as duas coisas juntas, aqui e no `MainActivity.kt`, sem tirar a trava.
    const PAGE: &str = "http://tauri.localhost";

    /// Quanto a atividade que acaba espera a fila. É a thread da tela que para, e quem
    /// reabre nesse momento espera junto: passar de 5 s faria o Android acusar travamento.
    const SETTLE: Duration = Duration::from_secs(2);

    #[tauri::mobile_entry_point]
    #[expect(clippy::expect_used, reason = "sem o Tauri não há tela para o erro")]
    fn run() {
        tauri::Builder::default()
            .plugin(store())
            .plugin(stay())
            .invoke_handler(handle)
            .run(tauri::generate_context!())
            .expect("o Tauri não abriu");
    }

    /// O banco, aberto antes da página. O lado em Kotlin avisa quando a atividade acaba.
    fn store() -> TauriPlugin<Wry> {
        plugin::Builder::new("store")
            .setup(|app, api| connect(app, &api))
            .build()
    }

    /// A página não sai do aplicativo: outro endereço tomaria o lugar das telas. A outra metade
    /// da trava é o `form-action` da política, em `tauri.conf.json`.
    fn stay() -> TauriPlugin<Wry> {
        plugin::Builder::new("stay")
            // O `blob:` tem a origem da página que o criou.
            .on_navigation(|_, url| {
                url.scheme() == "http" && url.origin().ascii_serialization() == PAGE
            })
            .build()
    }

    fn connect(app: &AppHandle, api: &PluginApi<Wry, ()>) -> Result<(), Box<dyn Error>> {
        let handle = app.clone();
        let bank = Arc::new(Bank::start(
            move || open(&handle),
            Store::cancel_imports,
            answer,
        ));
        app.manage(Arc::clone(&bank));
        // O Kotlin espera a volta da chamada, e com ela a fila.
        let ending: Channel = Channel::new(move |_| {
            bank.settle(SETTLE);
            Ok(())
        });
        let kotlin = api.register_android_plugin("com.neves.grimorio.dev", "StorePlugin")?;
        kotlin.run_mobile_plugin::<()>("connect", HashMap::from([("ending", ending)]))?;
        Ok(())
    }

    /// Os comandos da página. Comando `async` do Tauri viraria uma tarefa por pedido, e
    /// duas gravações seguidas poderiam trocar de ordem.
    fn handle(invoke: Invoke<Wry>) -> bool {
        let Invoke {
            message, resolver, ..
        } = invoke;
        let bank = message.webview_ref().state::<Arc<Bank>>();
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
        let store = open_file(&folder.join(FILE))?;
        Ok(store
            .with_cards(CardFolder::new(folder.join(CARDS)))
            .with_backups(BackupFolder::new(folder.join(BACKUPS))))
    }
}
