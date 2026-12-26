# Relatório do gate GPUI (Etapa 1)

**Veredito: pendente.** O gate exige medição no desktop (RTX 5060) e no notebook (Arc 140V). Os dois estavam offline em
2026-12-26. Sem os números deles não há merge nem Etapa 2.

## O que já está provado

|Item|Resultado|
|---|---|
|Resolução das dependências|um só `gpui-fast v0.1.24`; o `gpui` oficial não entra no `Cargo.lock`|
|`cargo xwin check` na VPS|passa|
|Release no CI (`windows-latest`)|compila e linka; um só manifesto|
|Release na VPS com `GPUI_SHADERS_DIR`|compila; ainda não foi executado em nenhum Windows|
|Tamanho do exe (VPS)|61,4 MB; o `V-Notch-Setup.exe` publicado da v0.5.0 tem 52,7 MB|

## Ensaio em runner do GitHub (não vale como gate)

Runner `windows-latest`, vídeo Hyper-V 1024x768 a 100%, sem GPU: o D3D11 roda por software. Exe compilado no próprio
runner. Uma rodada em vez de três, 20 s de descanso e 40 s de medição em vez de 60 e 120.

|Medida|A (`vnotch.exe`)|D (`--gpui-probe-warm`)|Limite|
|---|---|---|---|
|RAM privada|20,4 MB|46,8 MB|70 MB|
|RAM total|62,7 MB|100,4 MB|120 MB|
|CPU parado (% de um núcleo)|1,090|1,328|A + 0,3|

|Critério|No ensaio|
|---|---|
|Intervalo entre quadros|média de 17,6 a 19,5 ms, p99 de 31,5 a 32,9 ms, máximo 33,0 ms; o p99 passaria de 1,5x o período a 60 Hz, com desenho por software|
|Foco|igual antes e depois do clique na pílula|
|Clique fora da forma|ao lado e abaixo da pílula, `WindowFromPoint` devolve a janela de trás|
|Aparência a 100%|sem faixa de título e sem canto preto|
|Aparência a 150%|não testada|
|Modo invisível|a janela some da captura|

O driver NVIDIA pesa mais que o vídeo por software, então a RAM do ensaio não prevê a do desktop.

## Medição nos PCs

|Critério|Desktop|Notebook|
|---|---|---|
|RAM privada de D até 70 MB|pendente|pendente|
|RAM total de D até 120 MB|pendente|pendente|
|CPU parado, D menos A, até 0,3 ponto|pendente|pendente|
|p99 até 1,5x o período do monitor; nenhum quadro acima de 50 ms|pendente|pendente|
|Foco|pendente|pendente|
|Clique fora da forma|pendente|pendente|
|Aparência a 100% e 150%|pendente|pendente|
|Modo invisível|pendente|pendente|

O roteiro está na VPS: `~/.cache/vnotch-gpui-gate/run-pc.sh diego desktop` e
`~/.cache/vnotch-gpui-gate/run-pc.sh usuario@100.75.98.97 notebook`. Ele fecha o V-Notch, mede com uma cópia das
configurações em pasta temporária, clica uma vez na pílula de teste e reabre o V-Notch. Leva cerca de 25 minutos por PC.

## Pendências para o merge, se passar

- `rust/tools/crate_licenses.py` pede o texto de licença de `gpui-kit-1.1.0`, `mac-0.1.1`, `profiling-1.0.18`,
  `seahash-4.1.0` e `taffy-0.16.1` em `rust/tools/license-overrides/`.
- Apagar `src/gpui_ui/probe.rs` e as flags `--gpui-probe*`.
