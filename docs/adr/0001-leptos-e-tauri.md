# 0001 · Leptos nas telas, Tauri 2 no Android

Data: 22/12/2026. Estado: aceita, sujeita às provas 1, 2 e 3 (ADR 0005).

## Contexto

O site e o aplicativo de hoje são dois projetos em TypeScript, com cerca de 25 mil linhas cada e quase as mesmas telas. Toda função nova é feita duas vezes.

## Decisão

- As telas são escritas uma vez, em Leptos, com renderização no cliente e roteador no cliente.
- O aplicativo Android é um APK do Tauri 2 que carrega essas mesmas telas no WebView.
- Tela que só existe no celular fica atrás de uma capacidade detectada em tempo de execução, não de uma cópia da tela.

## Descartado

- **Dioxus:** numa comparação com a mesma página de prova, com canvas e `opt-level = "z"`, deu 233 KB de WebAssembly com gzip contra 106 KB do Leptos, e compilação incremental de 67 s contra 5 s (ADR 0003 do `f-neves/centelha`, 25/11/2026). O APK daquela comparação só foi compilado, nunca aberto num aparelho: ela não prova o Tauri no Android.
- **Renderização no servidor ou site estático gerado:** os dados são locais e atrás de conta; não há página pública a indexar.
- **Manter React Native só no aplicativo:** continuaria a duplicação que motivou a troca.
