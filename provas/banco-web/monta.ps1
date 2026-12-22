# Monta a prova em dist\. Precisa de wasm-bindgen 0.2.130 e de um clang com alvo
# WebAssembly: por padrão o do NDK do Android. Outro: -Clang <pasta com clang.exe>.
param([string]$Clang, [string]$WasmOpt, [string]$OptLevel = '3', [string]$Destino = 'dist')
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location $PSScriptRoot

if (-not $Clang) {
    $ndk = Get-ChildItem "$env:ANDROID_HOME\ndk" -Directory | Sort-Object { [version]$_.Name } | Select-Object -Last 1
    $Clang = "$ndk\toolchains\llvm\prebuilt\windows-x86_64\bin"
}
$env:CC_wasm32_unknown_unknown = "$Clang\clang.exe"
$env:AR_wasm32_unknown_unknown = "$Clang\llvm-ar.exe"
$env:CARGO_PROFILE_RELEASE_OPT_LEVEL = $OptLevel

cargo build --locked --release --lib --target wasm32-unknown-unknown
$alvo = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
if (Test-Path $Destino) { Remove-Item -Recurse $Destino }
wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section --out-dir "$Destino\pkg" "$alvo\wasm32-unknown-unknown\release\prova_banco_web.wasm"
$wasm = "$Destino\pkg\prova_banco_web_bg.wasm"
if ($WasmOpt) {
    & $WasmOpt $wasm -o $wasm "-O$OptLevel" --enable-bulk-memory --enable-nontrapping-float-to-int `
        --enable-sign-ext --enable-mutable-globals --enable-reference-types --enable-multivalue
}
Copy-Item www\* $Destino
