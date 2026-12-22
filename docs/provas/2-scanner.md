# Prova 2 · Scanner com a câmera atrás do WebView

Data: 22/12/2026. Estado: **em aberto**. Funciona no emulador; os dois limites do ADR 0005 (10 quadros por segundo com busca do contorno e mediana de até 1,5 s até o nome) só valem num aparelho real, e o teste no celular do autor foi adiado, sem data.

## Ambiente

- Programa: `provas/scanner/`, no ramo `app/002`, pacote `com.neves.grimorio.prova`, montado pelo CI em release com R8 e assinado na máquina com uma chave de teste. A montagem para o aparelho é a do commit `07d7a2c` (execução 51085106042).
- Tauri 2.13.1, CameraX 1.7.0, OpenCV 4.14.0, ML Kit `text-recognition` 16.0.1 (modelo no APK) ou `play-services-mlkit-text-recognition` 19.0.2 (modelo baixado), `compileSdk` 37, `minSdk` 26.
- Emulador Android 14 (API 34, `google_apis`, x86_64), WebView 113, câmera de cena virtual. As cartas são 28 fotos reais.

## Resultado no emulador

| Verificação | Resultado |
|---|---|
| Câmera atrás da página, botões por cima | aparece e os botões respondem |
| Permissão negada, negada para sempre, concedida nos ajustes | mensagem própria em cada caso |
| Tela inicial, tela bloqueada, outra câmera por cima | câmera solta e reaberta na volta; na ida à tela inicial leva cerca de 2 s |
| Fechar pelo botão e pelo Voltar | câmera solta |
| Girar a tela | a análise acompanha, depois de corrigida (abaixo) |
| Resultado das 20 cartas em texto | mostrado; o botão de copiar responde "Copiado" |

Montagem de cada teste, da mais antiga para a mais nova:

| Commit | O que rodou nele |
|---|---|
| `9400521` | permissões |
| `12aa1bf` | câmera atrás da página, outra câmera por cima, rodada 1 das 20 cartas |
| `8322e33` | rodada 2, larguras da faixa do nome, modelo pelo Google Play Services |
| `07d7a2c` | giro corrigido, rodada 3, copiar o resultado, tela inicial, bloqueio, fechar e Voltar |
| `e969fa2` | OpenCV oficial e reduzido, foto a foto |

Os 2 s da ida à tela inicial vêm de 4 medidas, de 1,9 a 2,0 s. Foram seis, e a câmera foi solta em todas, mas em duas a conta do tempo saiu negativa e não vale.

### Leitura

- Fotos passadas direto pela leitura: 23 têm nome em alfabeto latino, visível e de pé; 21 saíram certas. As duas que falham dependem da montagem: a 01 (letra trocada) e a 26 (carta não achada) até a `07d7a2c`; a 23 (contorno errado) e a 26 na `e969fa2`, que abre as fotos de outro jeito. Acento trocado contou como certo. O achado do contorno foi ajustado nessas mesmas fotos: carta nova pode ir pior.
- 20 fotos pela câmera virtual, três rodadas. São 20 das 23 aproveitáveis, com 10 nomes diferentes: ficaram fora a 02, a 14 e a 26, e a 26 é uma das que falham na leitura direta. **A amostra é um pouco mais fácil que o conjunto.**

| Rodada | Certas | Quadros/s com leitura | Até a 1ª leitura, só cartas certas | Até duas leituras iguais, todas as cartas |
|---|---|---|---|---|
| 1, tela em pé | 18 | 3,0 | 733 ms | 1.192 ms |
| 2, depois de girar, antes da correção | 0 | 2,0 | - | mais da metade falhou |
| 3, depois de girar, corrigida | 18 | 1,8 | 1.286 ms | 1.873 ms |

A taxa de quadros com busca do contorno, o outro número que o ADR 0005 pede, não foi registrada nas rodadas.

As duas cartas que faltam nas rodadas 1 e 3 são as mesmas (fotos 01 e 27), e não foram lidas; nenhum nome saiu errado nas rodadas 1 e 3.

Na rodada 2, com a faixa cortada no lugar errado, 7 cartas fecharam com texto que não é o nome, cada um lido igual duas vezes: "ampo de batalha neste turno.", "M&C 2024Wanh of the C", "Prome", "ing Witherbloom for her intercollege elective.", "Dhere they acquired their", "uuaps, and so shall" e "obbie Treving". As outras 13 não foram lidas. **Duas leituras iguais não garantem o nome: o produto tem de conferir o que foi lido contra o índice de cartas.**

O leitor de texto gasta de 85% a 90% do tempo do quadro (213 ms de 242 na rodada 1). O emulador divide a CPU com o resto da máquina: **estes tempos não servem para aprovar nem reprovar o limite**.

Critério usado na página: o nome só fecha com duas leituras seguidas iguais, de quadros feitos depois do toque. Carta errada ou não lida entra como falha na mediana da última coluna; a da primeira leitura conta só as certas.

### Modelo no APK ou baixado

| | No APK | Pelo Google Play Services |
|---|---|---|
| APK `arm64-v8a` sem assinatura | 48.189.295 bytes | 35.736.882 bytes |
| Primeira leitura, emulador | 1,5 a 2,6 s; 0,6 s na abertura em que as seis leituras seguintes estouraram 10 s; até 6,7 s com a máquina carregada | não leu: após 120 s ainda aguardava o download |

O emulador tinha rede. A causa da espera não foi apurada; falta medir no aparelho. Até lá, a escolha segura é o modelo no APK, que lê sem internet desde a primeira vez.

### OpenCV só com os módulos usados

`provas/scanner/opencv/montar.sh` compila `core` e `imgproc` da mesma versão 4.14.0 e troca as bibliotecas nativas do AAR oficial (commit `fb638aa`, execução 51094843773). No CI são cerca de 7 minutos a mais, só quando o script muda.

| `arm64-v8a`, sem assinatura | Oficial | Reduzido |
|---|---|---|
| `libopencv_java4.so` | 24.657.160 bytes | 8.585.928 bytes |
| APK com o modelo dentro | 48.189.295 bytes | 32.264.047 bytes |
| APK pelo Google Play Services | 35.736.882 bytes | 19.811.634 bytes |

No emulador, as duas dão o mesmo nome e o mesmo contorno nas 28 fotos (commit `e969fa2`, 21 de 23 aproveitáveis certas). Uma comparação anterior tinha mostrado diferença nas fotos 01 e 23, mas não valia: junto com o OpenCV tinha mudado a forma de abrir as fotos no `bench`. Isso mostra que a foto 23 está no limite do detector: uma conversão para cinza pouco diferente já troca o contorno escolhido.

Falta repetir em `arm64`. **A medida do aparelho usa o OpenCV oficial.**

## Defeitos achados e corrigidos

- **O scanner não abria no APK de release:** o R8 retirava construtores que o ML Kit chama por reflexão. A regra está em `consumer-rules.pro` do plugin e o produto precisa dela.
- **Girar deixava a análise uma posição atrasada:** o aviso de mudança do Android chega com a posição antiga. Agora ela é conferida a cada quadro.

## Limites conhecidos

- Carta deitada em relação à tela: o nome sai certo num sentido e, no outro, a faixa lida é a de baixo. Falta tentar os dois lados.
- Logo depois de ligar o emulador, seis leituras seguidas estouraram 10 s; não se repetiu na montagem final. Conferir no aparelho.

## O que veio do `card-vision`

- **Serviu:** desfoque, Canny 40/120 e limiar adaptativo, ordem dos cantos, proporção 63 x 88 e a ideia de endireitar e recortar a faixa do nome.
- **Mudou o contorno:** na versão portada, muitas das fotos falhavam (cerca de metade, contagem sem saída guardada), porque só o contorno externo contava e o tapete vencia a carta. Entraram os contornos internos, o limiar de Otsu e uma nota por proporção e preenchimento; saiu o retângulo aproximado.
- **Mudou a entrada:** o plano cinza do quadro da câmera no lugar da foto de 12 MP em disco. Nenhuma imagem é gravada.
- **Ficou de fora:** Expo, rodapé, arte e correção de reflexo.

## Falta, no aparelho do autor

- [ ] Quadros por segundo com busca do contorno, carta na mira: pelo menos 10. O resultado traz também a taxa com leitura do nome
- [ ] Antes da medida, a página precisa pôr as duas taxas no texto copiado: hoje as duas aparecem na tela do scanner, mas o texto só leva a de leitura
- [ ] Mediana em 20 cartas: até 1,5 s
- [ ] Botões, giro, bloqueio e volta
- [ ] Primeira leitura com o modelo do Google Play Services

## De onde vêm os números

As saídas ficam fora do repositório. As da rodada 3, do giro, do ciclo de vida, das fotos e da comparação do OpenCV foram gravadas em arquivo na hora. As destas medidas não foram, e saíram depois do registro de comandos da sessão, que guarda a saída completa:

- rodadas 1 e 2, e com elas as duas cartas em comum entre a 1 e a 3;
- primeiras leituras de 0,6 s, 2,6 s e 6,7 s do modelo no APK;
- os 120 s de espera pelo Google Play Services;
- as seis leituras de 10 s logo depois de ligar o emulador.

Sem saída guardada: a contagem de fotos que falhavam no contorno portado do `card-vision`.
