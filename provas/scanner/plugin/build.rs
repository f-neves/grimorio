const COMMANDS: &[&str] = &[
    "open",
    "close",
    "bench",
    "check_permissions",
    "request_permissions",
    "open_app_settings",
];

fn main() {
    tauri_plugin::Builder::new(COMMANDS)
        .android_path("android")
        .build();
}
