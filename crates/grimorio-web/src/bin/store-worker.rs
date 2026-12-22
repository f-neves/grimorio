//! O worker do banco. A página o carrega por `store-worker-loader.js`.

fn main() {
    #[cfg(target_arch = "wasm32")]
    grimorio_web::worker::start();
}
