# Relatório do gate GPUI (Etapa 1)

**Veredito: reprovado.** No desktop (RTX 5060), a RAM total com GPUI deu 124,2 MB, acima do limite de 120 MB. O CPU parado
também passou do limite, por 0,004 ponto, mas esse número é ruído (ver abaixo). O gate exige os dois PCs, então o notebook
não muda o veredito e não foi medido. Pelo plano, o port para aqui, sem merge.

## O que já está provado

|Item|Resultado|
|---|---|
|Resolução das dependências|um só `gpui-fast v0.1.24`; o `gpui` oficial não entra no `Cargo.lock`|
|`cargo xwin check` na VPS|passa|
|Release no CI (`windows-latest`)|compila e linka; um só manifesto|
|Release na VPS com `GPUI_SHADERS_DIR`|compila e roda no desktop|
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

## Medição no desktop

2026-12-26, RTX 5060 (driver 32.0.16.2147), escala de 125%, animação a 180 Hz, exe compilado na VPS. Três rodadas, 60 s de
descanso e 120 s de medição. O PC estava em uso, com vídeo no navegador.

|Rodada|A privada|A total|A CPU|D privada|D total|D CPU|
|---|---|---|---|---|---|---|
|1|29,9 MB|97,9 MB|4,434%|45,5 MB|124,2 MB|3,885%|
|2|35,4 MB|110,3 MB|3,620%|50,0 MB|133,6 MB|4,097%|
|3|32,4 MB|92,6 MB|3,793%|48,8 MB|121,7 MB|5,362%|
|Mediana|32,4 MB|97,9 MB|3,793%|48,8 MB|124,2 MB|4,097%|

|Critério|Medido|Resultado|
|---|---|---|
|RAM privada de D até 70 MB|48,8 MB|passa|
|RAM total de D até 120 MB|124,2 MB; as três rodadas passam de 120|**reprova**|
|CPU parado, D menos A, até 0,3 ponto|0,304|**reprova**; por rodada a diferença foi -0,55, +0,48 e +1,57, então a medida não separa o custo do GPUI do ruído|
|p99 até 1,5x o período do monitor (8,33 ms); nenhum quadro acima de 50 ms|pior p99 de 6,91 ms, máximo 10,73 ms|passa|
|Foco|janela em foco igual antes e depois do clique|passa|
|Clique fora da forma|ao lado e abaixo da pílula, devolve o navegador|passa|
|Aparência|sem faixa de título e sem canto preto a 125%; 100% só no ensaio; 150% não testada|incompleto|
|Modo invisível|a janela some da captura|passa|

O GPUI soma de 23 a 29 MB de RAM total por rodada. D mantém o Slint carregado, então é um teto do app final; quanto a
remoção do Slint devolveria não foi medido.

O roteiro está na VPS: `~/.cache/vnotch-gpui-gate/run-pc.sh diego desktop` e
`~/.cache/vnotch-gpui-gate/run-pc.sh usuario@100.75.98.97 notebook`. Ele fecha o V-Notch, mede com uma cópia das
configurações em pasta temporária, clica uma vez na pílula de teste e reabre o V-Notch.
O clique só acontece com a sessão desbloqueada e a pílula de teste sob o cursor; senão ele é pulado e o critério de foco fica
sem resultado (`CLICK SKIPPED` em `result.txt`). Leva cerca de 25 minutos por PC.

## Pendências para o merge, se o limite mudar

- Apagar `src/gpui_ui/probe.rs` e as flags `--gpui-probe*`.
- Licenças prontas neste branch. Dois casos sem arquivo no commit publicado: `seahash-4.1.0` usa o `LICENSE` de um commit
  posterior; `mac-0.1.1` não traz texto, e o README dele declara MIT/Apache-2.0 (usado como Apache-2.0).
