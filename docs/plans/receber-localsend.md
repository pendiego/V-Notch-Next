# Receber arquivos e texto de aparelhos LocalSend no notch

## Contexto
O [plano de envio](envio-localsend.md) deixou o notch só como remetente: o servidor de 53317 respondia 403 a todo `prepare-upload`. Agora o notch também **recebe**. Quem envia é um celular ou PC com o app oficial LocalSend (protocolo v2). O recebimento só funciona enquanto a configuração `clipboard_localsend` aplicada está ligada, como a descoberta.

## O que o usuário vê
- Uma oferta chega: o notch abre na aba LocalSend e mostra um cartão com o nome do remetente, o número de arquivos e o tamanho total (ou o texto, para mensagem), com **Aceitar** e **Recusar**. A pílula fechada também mostra o recebimento.
- Aceitar: o cartão mostra o progresso. Ao terminar, mostra "pronto" por 30 s com a pasta ou o texto recebido. Falha ou cancelamento pelo remetente ficam 10 s. O usuário pode dispensar o cartão antes.
- Recusar limpa o cartão na hora. Uma oferta sem resposta é recusada (403) após 120 s. Um remetente que desiste fechando a conexão (como o app oficial faz enquanto espera) cancela a oferta na hora: o cartão some e a vaga fica livre.
- Aberto: o botão **Abrir** só aparece para tipos passivos (imagens png/jpg/jpeg/gif/webp/bmp/ico/heic/avif, vídeo mp4/mkv/mov/webm/avi, áudio mp3/flac/wav/ogg/m4a/opus, pdf/txt/md/csv/json/log), pela última extensão. Para qualquer outro arquivo só há **Mostrar na pasta**.
- Mensagem de texto (um único arquivo de tipo texto com `preview`, como `isMessageRequestOf` do LocalSend): **Aceitar** responde 204 e guarda o texto na memória (`Saved.text`); nenhum arquivo é gravado. Recusar responde 403.
- Quando o aparelho que **recebe** exige PIN (resposta 401 ao `prepare-upload` do envio), a transferência vira `PinNeeded` e o cartão pede o PIN; `Hub::send_pin` refaz o mesmo envio para o mesmo aparelho. O notch não abre sozinho para o PIN (a pílula mostra o pedido), e o campo só pega o teclado depois que o usuário clica nele.

## Estados do hub
`Hub` continua sendo o único dono das transferências (`hub.rs`); o recebimento entra em `Snapshot.incoming: Option<Incoming>` (`localsend/incoming.rs`):

| Estado | Significado |
|---|---|
| `Asking { until }` | Oferta esperando o usuário (ou o prazo de 120 s). |
| `Receiving { percent, done }` | Arquivos chegando. |
| `Done(Saved)` | Recebido: pasta e arquivos, ou o texto. |
| `Failed(&'static str)` | Erro, com uma chave de texto do i18n. |
| `Cancelled` | O remetente cancelou. |

Ações do usuário: `accept_incoming(id)`, `decline_incoming(id)`, `cancel_incoming(id)`, `dismiss_incoming()`. O `id` é o de `Incoming.id`, o da oferta que o cartão mostrou; o receptor confere o id sob o próprio lock, então um clique num cartão velho nunca vale para a oferta seguinte. A pílula usa `SendPill { direction: Send | Receive, alias, state }` com `SendState::Asking` só no recebimento. Um cartão já encerrado não segura a vaga: o envio fica liberado enquanto ele aparece.

`Hub::cancel` de um envio libera a vaga na hora: a thread do envio fica desligada do hub (os eventos atrasados são ignorados) e o `release` roda uma vez quando ela termina. O `cancel` ao aparelho tem 5 s de prazo, e um upload sem nenhum byte por 60 s falha com `clipboard.sendFailed`.

## Configurações
Página File Tray, logo abaixo de "Enviar para o celular com o LocalSend" (`settings_ui/pages.rs`). Os valores que ligam rede são lidos de `live::baseline()` (aplicados), nunca do rascunho.

| Chave JSON | Padrão | Efeito |
|---|---|---|
| `LocalsendReceive` | ligado | Aceita ofertas (cada uma é perguntada). |
| `LocalsendAutoAccept` | desligado | Salva arquivos sem perguntar. Texto continua sempre perguntando. Há um aviso âmbar enquanto está ligado. |
| `LocalsendSaveDir` | vazio | Pasta de destino; vazio é a pasta Downloads do Windows. Escolhida por um seletor de pasta, com "Usar Downloads" para voltar. |
| `LocalsendPin` | vazio | PIN que o remetente digita; até 12 letras ou números, vazio desliga. Guardado selado com DPAPI no disco, como `CalendarSources`, em claro só na memória; fica fora do `.vns` exportado e uma importação mantém o PIN local. |

As linhas dependentes ficam apagadas (com o motivo) enquanto o LocalSend ou o recebimento estão desligados. O campo do PIN só aplica ao sair da caixa (Enter ou foco), e um valor inválido mantém o anterior com um aviso.

## Regras de segurança
- **Pergunta primeiro.** Toda oferta pede aceite, salvo `LocalsendAutoAccept` para arquivos. Mensagem de texto nunca é aceita sozinha.
- **PIN.** Com `LocalsendPin` definido, o `prepare-upload` sem o PIN certo recebe 401, e o remetente o digita de novo. A comparação é feita sobre o SHA-256 dos dois lados, então não vaza nem prefixo nem tamanho. Três PINs errados de um IP bloqueiam esse IP por 5 min (429); 30 errados de todos juntos em 5 min bloqueiam toda tentativa até a janela passar. A tabela por IP guarda no máximo 256 endereços.
- **Silêncio depois de recusar.** Recusar uma oferta faz as ofertas daquele IP receberem 403 por 60 s, sem cartão e sem abrir o notch. Mais de 5 ofertas de um IP em 60 s também silenciam o IP por 60 s.
- **Recusa antes de ler.** Recebimento desligado, IP silenciado, PIN errado ou faltando e vaga ocupada respondem pelo cabeçalho, antes de guardar o JSON do `prepare-upload`; do corpo só se lê um pouco (até 64 KiB, em até 30 s). Uma oferta tem no máximo 5000 arquivos (413) e nomes de até 1024 caracteres (400); todas as conexões juntas guardam até 16 MiB de JSON de oferta (503 além disso).
- **Prazos absolutos.** Handshake TLS 10 s, cabeçalho 10 s, corpo do `register` 30 s, corpo do `prepare-upload` 60 s no total; bytes pingados não esticam o prazo. Até 32 conexões ao mesmo tempo (503 além disso) e 8 por IP (a nona fecha sem resposta, porque a porta também fala TLS). Extensões de chunk e trailers somam no máximo 64 KiB por corpo; `Content-Length` duplicado, `Transfer-Encoding` duplicado ou os dois juntos são recusados (400).
- **Uma transferência por vez** em todo o hub: enquanto um envio roda, ou uma oferta está em `Asking` ou `Receiving`, outro `prepare-upload` recebe 409 e `Hub::send` é recusado (`clipboard.sendInProgress`).
- **Sessão presa ao IP.** O `sessionId` e os tokens por arquivo só valem para o IP que fez o `prepare-upload`; `upload` de outro IP, de arquivo ou token desconhecido, ou depois de cancelar, é recusado.
- **Nomes seguros.** O nome vem do remetente e é tratado como hostil: sem `..`, sem raiz nem letra de unidade, sem nomes reservados do Windows, sem caracteres inválidos; a estrutura de pastas do remetente fica dentro da pasta de destino. Um nome que já existe vira `nome (1).ext`.
- **Tamanho e espaço.** O total declarado é conferido contra o espaço livre antes de aceitar; o corpo recebido não pode passar do tamanho declarado do arquivo; o que falha no meio é apagado, junto com as pastas vazias que o upload criou. Um nome encurtado é conferido de novo contra os nomes reservados do Windows.
- **Marca da Web.** Antes de ir para o nome final, o arquivo ganha o fluxo `:Zone.Identifier` com `ZoneId=3`, então o Windows, o Office e o SmartScreen o tratam como baixado. Se a gravação falhar, só vai para o log.
- **Parar ganha da publicação.** A última renomeação acontece sob o lock da sessão e depois de olhar o sinal de parada: um Stop chega antes (nada aparece) ou depois (o arquivo fica).
- **Desligar revoga.** Com o recebimento desligado (a configuração, ou a aba LocalSend escondida sem aceite automático), o `tick` do receptor recusa a oferta que espera e encerra a sessão em andamento; uploads seguintes recebem 403.
- **Texto só na memória.** Mensagem aceita nunca vai para o disco nem para o log; o log registra só o tipo de fim e as contagens. Copiar a mensagem marca o conteúdo como fora do histórico e da nuvem da área de transferência do Windows (`CanIncludeInClipboardHistory` e `CanUploadToCloudClipboard` = 0). Erros do envio vão para o log sem a URL, que pode levar o PIN ou um token.
- **Rede.** Porta TCP 53317 de entrada; transferências só por HTTPS com o certificado autoassinado do app, e HTTP puro só nos anúncios e na página de pareamento do QR. Sem certificado utilizável o recebimento fica desligado (uma linha no log); o envio continua. Nada sai da rede local. O modo somente local não desliga o LocalSend.

## Documentos e textos
Os três Termos de Uso (seção 6), as três Políticas de Privacidade (seção 7 e tabelas de rede e de dados) e o README descrevem o recebimento. Textos de tela em `Locales/*.json`, grupos `localsend.*` e `settings.trayLocalSend.*`; só en e pt estão escritos à mão, as outras línguas caem no inglês.

## Verificação
- `cargo test -p vnotch-core --profile dev-fast --locked settings`: padrões, ida e volta, `null`/chave ausente e o PIN selado.
- `cargo test -p vnotch-core --profile dev-fast --locked --lib localsend`: o receptor (cancelamento na ativação, remetente que desconecta, ids, recusa antes de ler, limites, silêncio, PIN, desligar, publicação depois de parar), o HTTP (cabeçalhos de enquadramento, orçamento de chunk, prazos e limite por IP em loopback) e os nomes.
- Em um Windows: celular envia arquivo e texto; recusa; aceita; remetente cancela; PIN certo e errado; dois envios ao mesmo tempo (o segundo recebe 409); `AutoAccept` ligado; mudar a pasta de destino; Wi-Fi público bloqueando a entrada.
