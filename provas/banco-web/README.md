# Prova 4 do ADR 0005

SQLite em OPFS, chamado do Rust. O resultado está em `docs/provas/4-banco-no-navegador.md`.

```powershell
cargo test --locked --release
cargo build --locked --release --example native
.\monta.ps1
node prova.mjs dist target\release\examples\native.exe <pasta temporária>
node prova.mjs dist target\release\examples\native.exe <pasta temporária> --variantes
```

Precisa do Chrome, do Node 22 ou mais novo, do `wasm-bindgen` 0.2.130 e de um `clang` com alvo WebAssembly.
