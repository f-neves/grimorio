//! O aplicativo Android: a casca do Tauri que mostra as telas do `grimorio-ui`
//! num `WebView` e guarda o banco. As telas entram pelo binário `page`, em
//! WebAssembly.

#[cfg(not(target_arch = "wasm32"))]
pub mod album;
#[cfg(not(target_arch = "wasm32"))]
pub mod bank;
#[cfg(not(target_arch = "wasm32"))]
pub mod eye;
pub mod heard;
#[cfg(not(target_arch = "wasm32"))]
pub mod invite;
#[cfg(target_os = "android")]
mod lens;
pub mod opening;
#[cfg(not(target_arch = "wasm32"))]
pub mod seek;
#[cfg(not(target_arch = "wasm32"))]
pub mod shelf;
#[cfg(not(target_arch = "wasm32"))]
pub mod sight;
#[cfg(not(target_arch = "wasm32"))]
pub mod stay;

#[cfg(target_os = "android")]
mod shell {
    use std::collections::HashMap;
    use std::error::Error;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use grimorio_calls::answer;
    use grimorio_core::storage::StoreError;
    use grimorio_store::{BackupFolder, CardFolder, PrintFolder, Store};
    use tauri::async_runtime::spawn;
    use tauri::ipc::{Channel, Invoke, InvokeBody, InvokeMessage, InvokeResolver};
    use tauri::plugin::mobile::PluginInvokeError;
    use tauri::plugin::{self, PluginApi, PluginHandle, TauriPlugin};
    use tauri::{AppHandle, Manager, Wry};

    use crate::bank::{Bank, open_file, open_rehearsal};
    use crate::lens;
    use crate::stay::is_home;

    /// Arquivo novo, deste pacote. O do aplicativo antigo é outro, e fica como está.
    const FILE: &str = "grimorio.db";
    /// A pasta do índice de nomes, que se baixa de novo se sumir.
    const CARDS: &str = "cartas";
    /// Onde o backup do aplicativo antigo fica enquanto é importado.
    const BACKUPS: &str = "backup-que-chega";

    /// Quanto a atividade que acaba espera a fila. É a thread da tela que para, e quem
    /// reabre nesse momento espera junto: passar de 5 s faria o Android acusar travamento.
    const SETTLE: Duration = Duration::from_secs(2);

    #[tauri::mobile_entry_point]
    #[expect(clippy::expect_used, reason = "sem o Tauri não há tela para o erro")]
    fn run() {
        tauri::Builder::default()
            .plugin(store())
            .plugin(save())
            .plugin(stay())
            .plugin(lens::courier())
            .plugin(lens::plugin())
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

    /// O "Salvar como" do Android.
    struct Saver {
        kotlin: PluginHandle<Wry>,
        /// Do pedido à resposta. As tarefas do Tauri podem trocar a ordem de dois pedidos.
        is_busy: AtomicBool,
    }

    /// Quem guarda a leva da câmera enquanto ela é só um ensaio. A página o chama por um comando à
    /// parte: nenhum pedido dela tem como chegar ao banco de verdade.
    struct Rehearsal(Bank);

    fn save() -> TauriPlugin<Wry> {
        plugin::Builder::new("save")
            .setup(|app, api| {
                app.manage(Arc::new(Saver {
                    kotlin: api.register_android_plugin("com.neves.grimorio.dev", "SavePlugin")?,
                    is_busy: AtomicBool::new(false),
                }));
                Ok(())
            })
            .build()
    }

    /// Recusa toda navegação para fora do aplicativo.
    fn stay() -> TauriPlugin<Wry> {
        plugin::Builder::new("stay")
            .on_navigation(|_, url| is_home(url))
            .build()
    }

    fn connect(app: &AppHandle, api: &PluginApi<Wry, ()>) -> Result<(), Box<dyn Error>> {
        let handle = app.clone();
        let bank = Arc::new(Bank::start(
            move || open(&handle),
            Store::forget_page,
            answer,
        ));
        app.manage(Arc::clone(&bank));
        app.manage(Rehearsal(Bank::start(
            open_rehearsal,
            Store::forget_page,
            answer,
        )));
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
        let is_reader = |own: &str| own.starts_with("camera_") || own.starts_with("images_");
        if is_reader(message.command()) {
            return lens::handle(&message, resolver);
        }
        let bank = message.webview_ref().state::<Arc<Bank>>();
        match message.command() {
            "store_open" => bank.open(move |status| resolver.resolve(status)),
            "store_call" => ask(&bank, &message, resolver),
            "rehearsal_call" => {
                let Rehearsal(bank) = &*message.webview_ref().state::<Rehearsal>();
                ask(bank, &message, resolver);
            }
            "save_file" => {
                let InvokeBody::Json(args) = message.payload() else {
                    return false;
                };
                let args = args.clone();
                let saver = message.webview_ref().state::<Arc<Saver>>();
                let saver = Arc::clone(&saver);
                if saver.is_busy.swap(true, Ordering::AcqRel) {
                    resolver.reject("Já há um arquivo sendo salvo.");
                    return true;
                }
                // A resposta demora o que a pessoa demorar no seletor.
                spawn(async move {
                    let answer = saver
                        .kotlin
                        .run_mobile_plugin_async::<bool>("save", args)
                        .await;
                    saver.is_busy.store(false, Ordering::Release);
                    match answer {
                        Ok(is_done) => resolver.resolve(is_done),
                        Err(error) => resolver.reject(refusal(error)),
                    }
                });
            }
            _ => return false,
        }
        true
    }

    /// Leva a um banco o pedido em texto da página.
    fn ask(bank: &Bank, message: &InvokeMessage<Wry>, resolver: InvokeResolver<Wry>) {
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

    /// A frase do lado em Kotlin. O resto é erro da ligação, que não é texto para a tela.
    fn refusal(error: PluginInvokeError) -> String {
        match error {
            PluginInvokeError::InvokeRejected(why) => why.message,
            _ => None,
        }
        .unwrap_or_else(|| "Não deu para confirmar se o arquivo foi salvo.".to_owned())
    }

    fn open(app: &AppHandle) -> Result<Store, StoreError> {
        let folder = app.path().app_data_dir();
        let folder = folder.map_err(|error| StoreError::Failed(error.to_string()))?;
        let store = open_file(&folder.join(FILE))?;
        Ok(store
            .with_cards(CardFolder::new(folder.join(CARDS)))
            .with_prints(PrintFolder::new(folder.join(lens::PRINTS)))
            .with_backups(BackupFolder::new(folder.join(BACKUPS))))
    }
}
