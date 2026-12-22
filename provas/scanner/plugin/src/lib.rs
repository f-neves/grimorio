//! Liga o plugin Android do scanner. Os comandos vão direto da página ao
//! Kotlin; por aqui passam só texto e medidas.

use tauri::{
    Runtime,
    plugin::{Builder, TauriPlugin},
};

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("card-scanner")
        .setup(|_app, _api| {
            #[cfg(target_os = "android")]
            _api.register_android_plugin("com.neves.cardscanner", "CardScannerPlugin")?;
            Ok(())
        })
        .build()
}
